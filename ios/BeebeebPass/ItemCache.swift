import BeebeebWide
import Foundation

/// A ciphertext-only copy of each account vault's item list, so an unlock shows the list at once and then pulls only
/// what changed (pass-ios-launch 25). One file per vault in the app group container (`item-cache/<vault id>.cache`):
/// the vault revision of the last pull and, per item, its id and the item sealed with the crate's item seal
/// (`PassSession.sealItem`, the vault key). No title, user name, password or any other item field is written in clear,
/// and nothing here holds plaintext across a lock: `load` needs an unlocked session with the vault's key.
/// A missing, unreadable or foreign file (other vault, other key) gives `nil`, and the caller pulls everything.
enum ItemCache {
    /// One row of a pull reply with the item still as the crate's JSON (the Swift model drops fields the seal needs).
    struct Row {
        let id: String
        let deleted: Bool
        let json: String?
        /// The item's own revision; 0 when not known (an earlier file, a write without one).
        var revision: UInt64 = 0
        /// It is sealed with a key of its own (for the copy's `keyed` list).
        var keyed = false
    }

    /// The result of `pull`. `persist()` writes the cache; call it after the list is on screen.
    struct Pulled: @unchecked Sendable {
        let revision: UInt64
        let items: [VaultItem]
        /// False when `items` is the list that was passed in as `shown` (the server had nothing new).
        let changed: Bool
        /// The highest row revision in the answer, never below revision: that one stays below an item this version can't read.
        let reached: UInt64
        fileprivate let write: @Sendable () -> Void
        func persist() { write() }
    }

    private struct Stored: Codable {
        var v = 1
        let vault: String
        var revision: UInt64
        var ids: [String]
        var blobs: [Data]
        /// The vault key as the server lists it, wrapped under the account root (ciphertext): with it one item opens before
        /// any request. nil in a file written before pass-ios-launch 145.
        var key: String?
        /// Per item, its revision and whether it is sealed with a key of its own, in the order of `ids`. nil in a file
        /// written before pass-022 (the copy then sends revision 0 and `keyed: false`).
        var revs: [UInt64]? = nil
        var keyed: [Bool]? = nil
    }

    /// One item of a vault's copy, still sealed: it can be read from the file before the unlock.
    struct Sealed: Sendable {
        let vault: String
        let revision: UInt64
        let id: String
        let blob: Data
        let key: String?
    }

    /// The cache directory; tests point it at a scratch directory.
    nonisolated(unsafe) static var root: URL? = FileManager.default
        .containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId)?
        .appendingPathComponent("item-cache", isDirectory: true)

    private static let gate = NSLock()
    /// Bumped by `clear()`: a write that started before a sign-out is dropped.
    nonisolated(unsafe) private static var generation = 0
    /// The vault keys (wrapped) this process has seen in the files (`keepKey`).
    nonisolated(unsafe) private static var keys: [String: String] = [:]
    /// The vaults whose file was seen with every item's revision: `renew` does not read the file again for them.
    nonisolated(unsafe) private static var renewed: Set<String> = []

    // MARK: the three calls of the epic's interface

    /// The cached list of a vault, opened with the session's vault key and sorted by title, with the revision it was
    /// pulled at. `nil` when there is no usable cache.
    static func load(session s: PassSession, vaultId: String) -> (revision: UInt64, items: [VaultItem])? {
        guard let st = read(vaultId), let items = try? open(st, session: s) else { return nil }
        return (st.revision, items)
    }

    /// Seals the live rows of a full pull and writes them with its revision. A row that cannot be sealed (the session
    /// locked meanwhile) drops the whole write.
    static func save(session s: PassSession, vaultId: String, revision: UInt64, items rows: [Row]) {
        save(session: s, vaultId: vaultId, revision: revision, rows: rows, generation: currentGeneration())
    }

    /// Sign-out: no cache file stays in the app group.
    static func clear() {
        gate.lock(); defer { gate.unlock() }
        generation += 1; keys = [:]; renewed = []
        UnsavedLogins.forgetAccount()
        if let root { try? FileManager.default.removeItem(at: root) }
        if let u = PassKnown.fileURL { try? FileManager.default.removeItem(at: u) }
    }

    // MARK: one item (AutoFill)

    /// The sealed item, straight from the file. `nil`: no copy of that vault, or the copy does not have the item.
    static func sealed(vaultId: String, itemId: String) -> Sealed? {
        guard let st = read(vaultId), let i = st.ids.firstIndex(of: itemId) else { return nil }
        return Sealed(vault: vaultId, revision: st.revision, id: itemId, blob: st.blobs[i], key: st.key)
    }

    /// Opens that one item (its JSON) with no request and no other item decrypted. A copy without the vault key needs a
    /// session that has listed its vaults.
    static func open(session s: PassSession, _ c: Sealed) throws -> String {
        if let k = c.key { return try s.openItemWithKey(vaultId: c.vault, wrappedKey: k, itemId: c.id, envelope: c.blob) }
        return try s.openItem(vaultId: c.vault, itemId: c.id, envelope: c.blob)
    }

    /// The vaults that have a copy here.
    static func vaults() -> [String] {
        guard let root, let names = try? FileManager.default.contentsOfDirectory(atPath: root.path) else { return [] }
        return names.filter { $0.hasSuffix(".cache") }.map { String($0.dropLast(6)) }.filter(isId).sorted()
    }

    static func revision(vaultId: String) -> UInt64? { read(vaultId)?.revision }

    /// `load` for a session that has not listed its vaults: the copy's own vault key opens it, no request.
    static func loadAlone(session s: PassSession, vaultId: String) -> (revision: UInt64, items: [VaultItem])? {
        guard let st = read(vaultId) else { return nil }
        if let id = st.ids.first {
            guard let k = st.key, (try? s.openItemWithKey(vaultId: vaultId, wrappedKey: k, itemId: id, envelope: st.blobs[0])) != nil else { return nil }
        }
        guard let items = try? open(st, session: s) else { return nil }
        return (st.revision, items)
    }

    /// A vault this account left: its copy goes.
    static func forget(vaultId: String) {
        gate.lock(); defer { gate.unlock() }
        keys[vaultId] = nil; renewed.remove(vaultId)
        if let u = fileURL(vaultId) { try? FileManager.default.removeItem(at: u) }
    }

    /// Writes a pull made since `revision` into the file, as `pull` does; false when the file is not at that revision any more.
    @discardableResult
    static func apply(session s: PassSession, vaultId: String, from revision: UInt64, reply json: String) -> Bool {
        let g = currentGeneration()
        guard let d = try? rows(json) else { return false }
        if !d.rows.isEmpty { update(session: s, vaultId: vaultId, from: revision, to: d.revision, rows: d.rows, generation: g) }
        return read(vaultId)?.revision == (d.rows.isEmpty ? revision : d.revision)
    }

    // MARK: what AutoFill writes and reads beside the pulls

    /// An item this iPhone just saved goes into the copy at once, so the next fill has it. The copy's revision stays: the next
    /// pull still brings everything after it. Without a copy there is nothing to do: the vault is read whole then.
    static func put(session s: PassSession, vaultId: String, itemId: String, json: String, revision: UInt64 = 0) {
        let g = currentGeneration()
        guard var st = read(vaultId), isId(itemId), revision == 0 || revision > st.revision,   // the file holds everything up to its revision, also that an item is gone
              let row = sealed(s, vaultId, [Row(id: itemId, deleted: false, json: json, revision: revision)])?.first else { return }
        if let i = st.ids.firstIndex(of: itemId) {
            if revision > 0, let have = st.revs?[i], have > revision { return }   // a pull brought a newer one meanwhile
            st.blobs[i] = row.envelope
            if st.revs != nil { st.revs![i] = revision }
            if st.keyed != nil { st.keyed![i] = row.keyed }
        } else {
            st.ids.append(itemId); st.blobs.append(row.envelope)
            if st.revs != nil { st.revs!.append(revision) }
            if st.keyed != nil { st.keyed!.append(row.keyed) }
        }
        write(st, generation: g)
    }

    /// An item this iPhone just moved to the trash leaves the copy.
    static func drop(vaultId: String, itemId: String) { drop(vaultId: vaultId, itemIds: [itemId]) }

    /// The same for several items of one vault, with one read and one write.
    static func drop(vaultId: String, itemIds: Set<String>) {
        let g = currentGeneration()
        guard !itemIds.isEmpty, var st = read(vaultId) else { return }
        let stay = st.ids.indices.filter { !itemIds.contains(st.ids[$0]) }
        guard stay.count < st.ids.count else { return }
        let ids = stay.map { st.ids[$0] }, blobs = stay.map { st.blobs[$0] }
        let revs = st.revs, keyed = st.keyed
        st.ids = ids; st.blobs = blobs
        if let revs = revs { st.revs = stay.map { revs[$0] } }
        if let keyed = keyed { st.keyed = stay.map { keyed[$0] } }
        write(st, generation: g)
    }

    /// Makes the copy the session's own, so one item can be read without listing the whole vault: true when the session
    /// has the copy's revision now. False for an offline vault; true when the session's cache already holds the vault.
    /// Else the file is read and, when it has every item's revision, loaded without a list; false when that fails.
    @discardableResult
    static func hold(session s: PassSession, vaultId: String) -> Bool {
        if s.isLocal() { return false }
        if ((try? s.copyRevision(vaultId: vaultId)) ?? 0) > 0 { return true }
        guard let st = read(vaultId), st.revs != nil else { return false }
        let rows: [CopyRow] = st.ids.indices.map { i in
            CopyRow(id: st.ids[i], revision: st.revs?[i] ?? 0, keyed: st.keyed?[i] ?? false, envelope: st.blobs[i])
        }
        do {
            _ = try s.loadCopy(vaultId: st.vault, revision: st.revision, rows: rows, list: false)
            return true
        } catch { return false }
    }

    /// The item's JSON as the server has it now; with no network or a server that is down, as the copy has it.
    /// nil: deleted, in the trash or never there. The session has listed its vaults (or has the kept rows, `VaultRowsCache.load`).
    static func current(session s: PassSession, vaultId: String, itemId: String) throws -> String? {
        try row(session: s, vaultId: vaultId, itemId: itemId)?.json
    }

    /// The same as a row: nil when it was never there; deleted or in the trash is `deleted`, without `json`.
    /// `live`: only the server's answer counts, no network and a server that is down throw.
    static func row(session s: PassSession, vaultId: String, itemId: String, live: Bool = false) throws -> Row? {
        let copy = read(vaultId)
        var found: Row?
        if let copy, let i = copy.ids.firstIndex(of: itemId) {
            found = Row(id: itemId, deleted: false, json: try s.openItem(vaultId: vaultId, itemId: itemId, envelope: copy.blobs[i]),
                        revision: copy.revs?[i] ?? 0, keyed: copy.keyed?[i] ?? false)
        }
        do {
            let news = try rows(try reply(s, vaultId, since: copy?.revision ?? 0, live: live)).rows
            if let row = news.first(where: { $0.id == itemId }) { found = row }
        } catch { guard !live, keepsCopy(error), copy != nil else { throw error } }
        return found.map { r in
            let trashed = r.json.flatMap { try? JSONDecoder().decode(PassItem.self, from: Data($0.utf8)) }?.trashed != nil
            return r.deleted || trashed ? Row(id: itemId, deleted: true, json: nil) : r
        }
    }

    /// One live pull since the copy's revision answers both questions about a login: is it there (`row`), and is it
    /// there under another id (`items`)? The copy's items are the base; the reply's changes come on top. The file stays at
    /// its revision, so whoever shows a list from it still gets these changes with the next pull.
    static func look(session s: PassSession, vaultId: String, itemId: String) throws -> (row: Row?, items: [VaultItem]) {
        let copy = read(vaultId)
        var base: [VaultItem] = []
        if let copy { base = (try? open(copy, session: s)) ?? [] }
        let json = try reply(s, vaultId, since: copy?.revision ?? 0, live: true)
        let d = try rows(json)
        let live = try Decode.items(json, vault: vaultId)
        let items = merge(base, changed: Set(d.rows.map(\.id)), live: live)
        var found: Row?
        if let r = d.rows.first(where: { $0.id == itemId }) { found = r }
        else if let copy, let i = copy.ids.firstIndex(of: itemId) {
            found = Row(id: itemId, deleted: false, json: try s.openItem(vaultId: vaultId, itemId: itemId, envelope: copy.blobs[i]),
                        revision: copy.revs?[i] ?? 0, keyed: copy.keyed?[i] ?? false)
        }
        guard let found else { return (nil, items) }
        let trashed = found.json.flatMap { try? JSONDecoder().decode(PassItem.self, from: Data($0.utf8)) }?.trashed != nil
        return (found.deleted || trashed ? Row(id: itemId, deleted: true, json: nil) : found, items)
    }

    /// The changes since a revision. `live`: no network throws; else the crate can say "nothing new" then.
    private static func reply(_ s: PassSession, _ vaultId: String, since: UInt64, live: Bool) throws -> String {
        live ? try s.pullItemsLive(vaultId: vaultId, since: since) : try s.pullItems(vaultId: vaultId, since: since)
    }

    /// Every item of the copy as the crate's JSON; nil when there is no copy or it does not open.
    static func rawItems(session s: PassSession, vaultId: String) -> [(id: String, json: String)]? {
        guard let st = read(vaultId) else { return nil }
        return try? zip(st.ids, st.blobs).map { ($0, try s.openItem(vaultId: vaultId, itemId: $0, envelope: $1)) }
    }

    /// The request got no answer (no network, or a session the server ended: `EndedSessionFetch`), as the crate words it.
    static func isOffline(_ e: Error) -> Bool {
        switch e {
        case FetchError.Network: return true
        case PassFfiError.Failed(let m): return m.hasPrefix("network")
        default: return false
        }
    }

    /// The server refused for the plan (`plan_refusal_in`), as the crate words it.
    static func isPlan(_ e: Error) -> Bool {
        guard case PassFfiError.Failed(let m) = e else { return false }
        return planRefusalIn(message: m, known: nil) != nil
    }

    /// The server says it is gone: 403 or 404, and not a refusal for the plan.
    static func isGone(_ e: Error) -> Bool {
        if isPlan(e) { return false }
        if case PassFfiError.Failed(let m) = e { return m.hasPrefix("http 403") || m.hasPrefix("http 404") }
        return false
    }

    /// The copy still counts and must be kept: no answer, or any refusal but a signed-out one (401), and not gone.
    static func keepsCopy(_ e: Error) -> Bool {
        if isOffline(e) { return true }
        if isGone(e) { return false }
        if case PassFfiError.Failed(let m) = e { return m.hasPrefix("http ") && !m.hasPrefix("http 401") }
        return false
    }

    // MARK: pull

    /// The vault's list as the server has it now. With a cache (or the list `shown` from `load`), only the rows since
    /// its revision are pulled and its changes and tombstones are applied; without one, everything is pulled. `live`: as in `row`.
    static func pull(session s: PassSession, vaultId: String, shown: (revision: UInt64, items: [VaultItem])?, live: Bool = false) throws -> Pulled {
        let g = currentGeneration()
        if let base = shown ?? load(session: s, vaultId: vaultId) {
            let json: String
            do { json = try reply(s, vaultId, since: base.revision, live: live) }
            catch where !live && keepsCopy(error) {
                return Pulled(revision: base.revision, items: base.items, changed: shown == nil, reached: base.revision) {}
            }
            let d = try rows(json)
            if d.rows.isEmpty { return Pulled(revision: base.revision, items: base.items, changed: shown == nil, reached: base.revision) {
                keepKey(session: s, vaultId: vaultId, generation: g)
                renew(session: s, vaultId: vaultId)
            } }
            let items = merge(base.items, changed: Set(d.rows.map(\.id)), live: try Decode.items(json, vault: vaultId))
            return Pulled(revision: d.revision, items: items, changed: true, reached: max(d.revision, d.rows.map(\.revision).max() ?? 0)) {
                update(session: s, vaultId: vaultId, from: base.revision, to: d.revision, rows: d.rows, generation: g)
                renew(session: s, vaultId: vaultId)
            }
        }
        return try full(session: s, vaultId: vaultId, cache: true, live: live, generation: g)
    }

    /// Everything, with no cache read. `cache: false` (the offline vault, whose store is already on this iPhone) also writes none.
    static func full(session s: PassSession, vaultId: String, cache: Bool) throws -> Pulled {
        try full(session: s, vaultId: vaultId, cache: cache, generation: currentGeneration())
    }

    /// All of a vault from the start, as the server has it now; no network and any refusal throw, and nothing is written
    /// until `persist()`.
    static func everything(session s: PassSession, vaultId: String) throws -> Pulled {
        try full(session: s, vaultId: vaultId, cache: true, live: true, generation: currentGeneration())
    }

    private static func full(session s: PassSession, vaultId: String, cache: Bool, live: Bool = false, generation g: Int) throws -> Pulled {
        let json = try reply(s, vaultId, since: 0, live: live)
        let items = sorted(try Decode.items(json, vault: vaultId))
        let head = try? JSONDecoder().decode(Head.self, from: Data(json.utf8))
        return Pulled(revision: head?.revision ?? 0, items: items, changed: true, reached: head?.reached ?? 0) {
            guard cache, let d = try? rows(json) else { return }
            // In the list's order, so the next unlock sorts an already sorted list.
            var at: [String: Int] = [:]
            for (i, it) in items.enumerated() { at[it.id] = i }
            let ordered = d.rows.sorted { (at[$0.id] ?? Int.max) < (at[$1.id] ?? Int.max) }
            save(session: s, vaultId: vaultId, revision: d.revision, rows: ordered, generation: g)
        }
    }

    /// A list with the rows of a later pull applied: every changed id leaves, the live (not deleted, not trashed) ones
    /// come back in their new form.
    static func merge(_ base: [VaultItem], changed: Set<String>, live: [VaultItem]) -> [VaultItem] {
        sorted(base.filter { !changed.contains($0.id) } + live)
    }

    static func sorted(_ items: [VaultItem]) -> [VaultItem] {
        items.sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending }
    }

    /// The rows of a pull reply (`{"revision": n, "items": [{"id", "deleted", "item"}]}`).
    static func rows(_ json: String) throws -> (revision: UInt64, rows: [Row]) {
        guard let o = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let list = o["items"] as? [[String: Any]] else { throw PassFfiError.Failed(message: "bad format: pull reply") }
        let rows: [Row] = try list.map { e in
            guard let id = e["id"] as? String else { throw PassFfiError.Failed(message: "bad format: pull row") }
            let deleted = (e["deleted"] as? Bool) ?? false
            var item: String?
            if !deleted, let it = e["item"] as? [String: Any] {
                item = String(data: try JSONSerialization.data(withJSONObject: it, options: [.withoutEscapingSlashes]), encoding: .utf8)
            }
            return Row(id: id, deleted: deleted, json: item, revision: (e["revision"] as? NSNumber)?.uint64Value ?? 0)
        }
        return ((o["revision"] as? NSNumber)?.uint64Value ?? 0, rows)
    }

    /// An earlier version's file has no per-item revision: one full pull writes them, behind the list and once per vault.
    private static func renew(session s: PassSession, vaultId: String) {
        gate.lock(); let done = renewed.contains(vaultId); gate.unlock()
        guard !done, !Bundle.main.bundlePath.hasSuffix(".appex"), !s.isLocal() else { return }
        if read(vaultId)?.revs != nil { gate.lock(); renewed.insert(vaultId); gate.unlock(); return }
        try? everything(session: s, vaultId: vaultId).persist()
    }

    private struct Head: Decodable {
        struct Row: Decodable { let revision: UInt64? }
        let revision: UInt64
        let items: [Row]?
        var reached: UInt64 { max(revision, items?.compactMap(\.revision).max() ?? 0) }
    }

    // MARK: file

    fileprivate static func currentGeneration() -> Int { gate.lock(); defer { gate.unlock() }; return generation }
    /// `write`, unless a sign-out came since `g`.
    fileprivate static func unlessCleared(since g: Int, _ write: () -> Void) { gate.lock(); defer { gate.unlock() }; if g == generation { write() } }

    private static func isId(_ s: String) -> Bool {
        !s.isEmpty && s.utf8.allSatisfy { ($0 >= 48 && $0 <= 57) || ($0 >= 65 && $0 <= 90) || ($0 >= 97 && $0 <= 122) || $0 == 45 }
    }

    static func fileURL(_ vaultId: String) -> URL? {
        guard isId(vaultId) else { return nil }
        return root?.appendingPathComponent(vaultId + ".cache")
    }

    private static func read(_ vaultId: String) -> Stored? {
        guard let u = fileURL(vaultId), let data = try? Data(contentsOf: u),
              var st = try? PropertyListDecoder().decode(Stored.self, from: data),
              st.v == 1, st.vault == vaultId, st.ids.count == st.blobs.count, st.ids.allSatisfy(isId) else { return nil }
        if st.revs?.count != st.ids.count || st.keyed?.count != st.ids.count { st.revs = nil; st.keyed = nil }
        return st
    }

    /// One call seals a vault's live rows with the crate's item seal; nil when one cannot be sealed (the session locked
    /// meanwhile, or a row is not a UUID), which drops the whole write.
    private static func sealed(_ s: PassSession, _ vaultId: String, _ rows: [Row]) -> [CopyRow]? {
        var items: [CopyItem] = []
        for r in rows where !r.deleted {
            guard let j = r.json, isId(r.id) else { return nil }
            items.append(CopyItem(id: r.id, revision: r.revision, item: j))
        }
        return try? s.sealCopy(vaultId: vaultId, items: items)
    }

    /// Opens every sealed item with one call to the crate and decodes the list like a pull reply. Throws when the crate
    /// refuses (foreign key, locked session). A file without `revs` sends revision 0 and `keyed: false` for every row.
    private static func open(_ st: Stored, session s: PassSession) throws -> [VaultItem] {
        let rows: [CopyRow] = st.ids.indices.map { i in
            CopyRow(id: st.ids[i], revision: st.revs?[i] ?? 0, keyed: st.keyed?[i] ?? false, envelope: st.blobs[i])
        }
        guard let json = try s.loadCopy(vaultId: st.vault, revision: st.revision, rows: rows, list: true) else { return [] }
        return sorted(try Decode.items(json, vault: st.vault))
    }

    private static func save(session s: PassSession, vaultId: String, revision: UInt64, rows: [Row], generation g: Int) {
        guard let out = sealed(s, vaultId, rows) else { return }
        var st = Stored(vault: vaultId, revision: revision, ids: out.map(\.id), blobs: out.map(\.envelope), key: listedKey(s, vaultId))
        st.revs = out.map(\.revision)
        st.keyed = out.map(\.keyed)
        write(st, generation: g)
    }

    /// Applies a later pull to the file: seals the changed rows, drops the tombstones. The file may have
    /// moved on since `from`, not past `to`: the rows hold everything after `from`. Skipped otherwise.
    private static func update(session s: PassSession, vaultId: String, from: UInt64, to: UInt64, rows: [Row], generation g: Int) {
        guard var st = read(vaultId), st.revision == from || st.revision > from && st.revision < to else { return }
        var at: [String: Int] = [:]
        for (i, id) in st.ids.enumerated() { at[id] = i }
        var gone = Set<Int>()
        var live: [Row] = []
        for r in rows {
            // An item saved here after that pull was asked stays as it is (`put`): the next pull brings what came after `to`.
            if let i = at[r.id], let have = st.revs?[i], have > r.revision, r.revision > 0 { continue }
            if r.deleted || r.json == nil {
                if let i = at[r.id] { gone.insert(i) }
                continue
            }
            guard r.json != nil, isId(r.id) else { return }
            live.append(r)
        }
        var byId: [String: CopyRow] = [:]
        if !live.isEmpty {
            guard let out = sealed(s, vaultId, live) else { return }
            for r in out { byId[r.id] = r }
        }
        let hadRevs = st.revs != nil && st.keyed != nil
        var revs = st.revs ?? [], keyed = st.keyed ?? []
        for r in live {
            guard let one = byId[r.id] else { return }
            if let i = at[r.id] {
                st.blobs[i] = one.envelope
                if hadRevs { revs[i] = one.revision; keyed[i] = one.keyed }
                gone.remove(i)
            } else {
                at[r.id] = st.ids.count; st.ids.append(r.id); st.blobs.append(one.envelope)
                if hadRevs { revs.append(one.revision); keyed.append(one.keyed) }
            }
        }
        if !gone.isEmpty {
            let keep = st.ids.indices.filter { !gone.contains($0) }
            st.ids = keep.map { st.ids[$0] }
            st.blobs = keep.map { st.blobs[$0] }
            if hadRevs { revs = keep.map { revs[$0] }; keyed = keep.map { keyed[$0] } }
        }
        if hadRevs { st.revs = revs; st.keyed = keyed }
        st.revision = to
        st.key = listedKey(s, vaultId) ?? st.key
        write(st, generation: g)
    }

    fileprivate static func listedKey(_ s: PassSession, _ vaultId: String) -> String? { (try? s.wrappedVaultKey(vaultId: vaultId)) ?? nil }

    /// Nothing changed in the vault: the file still gets the vault key when it has none, or another one. Read once per process.
    private static func keepKey(session s: PassSession, vaultId: String, generation g: Int) {
        guard let k = listedKey(s, vaultId) else { return }
        gate.lock(); let known = keys[vaultId] == k; gate.unlock()
        guard !known, var st = read(vaultId) else { return }
        if st.key != k { st.key = k; write(st, generation: g) }
        gate.lock(); if g == generation { keys[vaultId] = k }; gate.unlock()
    }

    private static func write(_ st: Stored, generation g: Int) {
        let enc = PropertyListEncoder(); enc.outputFormat = .binary
        guard let u = fileURL(st.vault), let data = try? enc.encode(st) else { return }
        gate.lock(); defer { gate.unlock() }
        guard g == generation else { return }   // a sign-out came in between
        if let root { makeFolder(root) }
        try? data.write(to: u, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    /// A folder of the app group for sealed files; never in a backup.
    fileprivate static func makeFolder(_ folder: URL) {
        let fm = FileManager.default
        guard !fm.fileExists(atPath: folder.path) else { return }
        try? fm.createDirectory(at: folder, withIntermediateDirectories: true,
                                attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        var dir = folder, v = URLResourceValues(); v.isExcludedFromBackup = true
        try? dir.setResourceValues(v)
    }
}

/// Passwords AutoFill could not write into the vault (the plan ended, no network, an ended session) while the site's form already
/// holds them. One capture is one entry: a file with an id of its own, sealed with the vault key like the copies, never changed or
/// merged with another one. They exist nowhere else, so they lie in a folder of their own that nothing empties: not
/// `ItemCache.clear()`, not a sign-out and not another account's sign-in (which cannot open them). An entry goes only when its
/// password was read back from the vault (the login's own or one of its history), or by the person's Delete.
/// AutoFill shows each for its site with Copy; `flush` writes them as soon as the vault takes writes again.
enum UnsavedLogins {
    fileprivate struct Stored: Codable {
        let vault: String, id: String
        /// The whole item as it was captured, and the vault's item it was made from (none: a new login). Sealed under `id`.
        let blob: Data, before: Data?
        /// When it was captured (ms); always later than the entries that waited for the login then, and than the login itself.
        let time: Int64
        /// Where it goes, decided before the first write, so that a flush that was cut off goes on in the same login: the login's id,
        /// and its `updated` then. 0: the vault has no such login yet; nil: nothing was written.
        var login: String, began: Int64?
        /// The vault key as the server listed it at the capture, wrapped under the account root (ciphertext): it opens the entry when the
        /// vault is gone. nil in an entry of an earlier build.
        let key: String?
        /// The form was submitted with this password: that is a use of the login. Else a suggested password, only filled so far
        /// (nil in an entry of an earlier build).
        var submitted: Bool?
        /// Until this time (ms) only the sheet that made it knows it; 0: released; nil: not made ahead.
        var ahead: Int64?
        /// It was an ordinary waiting entry before a sheet took it over (`keepAhead`), also when that sheet never ended.
        var kept: Bool?
    }

    struct Entry: Identifiable, Sendable {
        fileprivate let stored: Stored, json: String, beforeJson: String?, before: PassItem?
        let item: PassItem
        var id: String { stored.id }
        var vaultId: String { stored.vault }
        /// For a login that is in the vault; false: a login the vault does not have.
        var isUpdate: Bool { stored.began != 0 }
        /// The id of that login.
        var login: String { stored.login }
    }

    /// A password sealed before the vault list is asked (`keepAhead`); `login`: the id it gets in the vault.
    /// `kept`: it was an ordinary waiting entry already, or its password was filled already. `until`: the time this sheet wrote.
    struct Ahead: Sendable { let id: String, vault: String, login: String, kept: Bool, until: Int64 }

    private static let ext = "unsaved"
    private static let flushing = NSLock()
    /// Around "is it still there" and the write after it: a deleted entry never comes back.
    private static let files = NSLock()
    nonisolated(unsafe) private static var lastFlush = Date.distantPast

    private static var folder: URL? { ItemCache.root?.deletingLastPathComponent().appendingPathComponent("unsaved-logins", isDirectory: true) }
    private static func fileURL(_ id: String) -> URL? { folder?.appendingPathComponent(id + "." + ext) }

    /// Every entry on this iPhone, oldest first; entries that are still ahead are left out.
    private static func all() -> [Stored] { every().filter { ($0.ahead ?? 0) <= Int64(Date().timeIntervalSince1970 * 1000) } }

    /// Every entry on this iPhone, oldest first, also those still ahead (only `keepAhead` looks at those).
    private static func every() -> [Stored] {
        guard let folder, let names = try? FileManager.default.contentsOfDirectory(atPath: folder.path) else { return [] }
        return names.filter { $0.hasSuffix("." + ext) }
            .compactMap { (try? Data(contentsOf: folder.appendingPathComponent($0))).flatMap { try? PropertyListDecoder().decode(Stored.self, from: $0) } }
            .sorted { ($0.time, $0.id) < ($1.time, $1.id) }
    }

    private static func store(_ e: Stored) -> Bool {
        let enc = PropertyListEncoder(); enc.outputFormat = .binary
        guard let folder, let u = fileURL(e.id), let data = try? enc.encode(e) else { return false }
        ItemCache.makeFolder(folder)
        return (try? data.write(to: u, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])) != nil
    }

    private static func open(_ e: Stored, session s: PassSession) -> Entry? {
        func json(_ d: Data) -> String? { unseal(d, of: e, session: s) }
        guard let j = json(e.blob), let item = decode(j) else { return nil }
        let before = e.before.flatMap(json)
        return Entry(stored: e, json: j, beforeJson: before, before: before.flatMap(decode), item: item)
    }

    /// With the vault's key, or when the account does not have that vault any more with the one in the entry. In travel mode a vault
    /// that is not listed is hidden, and its entries with it. The offline vault has the ids and keys of the vaults it was copied from,
    /// also of those others can open: there only the entry's own key says whose it is, so another account's entry stays locked.
    private static func unseal(_ d: Data, of e: Stored, session s: PassSession) -> String? {
        if travelling, ItemCache.listedKey(s, e.vault) == nil, (try? s.isLocal()) != true { return nil }
        if e.key == nil || (try? s.isLocal()) != true, let j = try? s.openItem(vaultId: e.vault, itemId: e.id, envelope: d) { return j }
        return e.key.flatMap { try? s.openItemWithKey(vaultId: e.vault, wrappedKey: $0, itemId: e.id, envelope: d) }
    }

    private static func decode(_ json: String) -> PassItem? { try? JSONDecoder().decode(PassItem.self, from: Data(json.utf8)) }
    private static func raw(_ json: String) -> [String: Any]? { (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any] }

    /// The ids of all entries on this iPhone, also those this session cannot open.
    static func ids() -> Set<String> {
        guard let folder, let names = try? FileManager.default.contentsOfDirectory(atPath: folder.path) else { return [] }
        return Set(names.filter { $0.hasSuffix("." + ext) }.map { String($0.dropLast(ext.count + 1)) })
    }

    /// Every login an entry on this iPhone is for, also of entries nobody here can open: `TrashSweep` leaves them in Trash. Read from
    /// the files as they are now. nil: one of them could not be read, so nothing is known.
    static func logins() -> Set<String>? {
        guard let folder else { return nil }
        guard FileManager.default.fileExists(atPath: folder.path) else { return [] }
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: folder.path) else { return nil }
        var out = Set<String>()
        for name in names where name.hasSuffix("." + ext) {
            let u = folder.appendingPathComponent(name)
            guard let d = try? Data(contentsOf: u), let e = try? PropertyListDecoder().decode(Stored.self, from: d) else {
                if FileManager.default.fileExists(atPath: u.path) { return nil }
                continue   // it went into the vault meanwhile
            }
            out.formUnion([e.login, e.id])   // a new login can take the id of its first entry
        }
        return out
    }

    /// The entries this session can open, oldest first.
    static func list(session s: PassSession) -> [Entry] { all().compactMap { open($0, session: s) } }
    /// Those for one login.
    static func waiting(session s: PassSession, vaultId: String, login: String) -> [Entry] {
        all().filter { $0.vault == vaultId && $0.login == login }.compactMap { open($0, session: s) }
    }
    static func has(_ id: String) -> Bool { fileURL(id).map { FileManager.default.fileExists(atPath: $0.path) } ?? false }
    /// It still waits, and travel mode does not hide its vault. `vaults`: those the server lists now; the session may know older ones.
    static func isShown(_ e: Entry, vaults: Set<String>) -> Bool { has(e.id) && (!travelling || vaults.contains(e.vaultId)) }
    static func forget(_ id: String) { files.withLock { if let u = fileURL(id) { try? FileManager.default.removeItem(at: u) } } }

    /// Seals `json` as an entry. `before`: the vault's item it was made from; nil: a new login. Returns the id of the login it goes
    /// into (another one than `itemId` when an entry of the same new login waits already); nil: it is not on this iPhone.
    /// `asked`: the request could ask the person; only then is another password for the same user name and address the newer one of
    /// that login. A suggested password nobody submitted is not.
    static func keep(session s: PassSession, vaultId: String, itemId: String, json: String, before: String?, asked: Bool) -> String? {
        guard let item = decode(json) else { return nil }
        var login = itemId
        if before == nil {
            let same = list(session: s).filter {
                $0.vaultId == vaultId && !$0.isUpdate
                    && (isSameSignUp($0.item, item) || asked && item.username != nil && sameUser($0.item, item) && shareAddress($0.item, item))
            }
            if let e = same.last(where: { sameUser($0.item, item) }) ?? same.last { login = e.stored.login }
        }
        let last = waiting(session: s, vaultId: vaultId, login: login).last
        // The very same capture once more: "Try again", or iOS's second request of one sign-up, that can come without the user name.
        // Not when the login was changed since then: this capture is the later one.
        if let last, last.item.password == item.password, holds(last.item, item),
           last.stored.time >= before.flatMap(decode)?.updated ?? 0 {
            if asked, last.stored.submitted != true {
                files.withLock { if var e = all().first(where: { $0.id == last.id }) { e.submitted = true; _ = store(e) } }
            }
            return login
        }
        let id = newId()
        guard let blob = try? s.sealItem(vaultId: vaultId, itemId: id, itemJson: json) else { return nil }
        var from: Data?
        if let before {
            from = try? s.sealItem(vaultId: vaultId, itemId: id, itemJson: before)
            if from == nil { return nil }
        }
        let e = Stored(vault: vaultId, id: id, blob: blob, before: from, time: max(item.updated, (last?.stored.time ?? 0) + 1),
                       login: login, began: before == nil ? 0 : nil, key: ItemCache.listedKey(s, vaultId), submitted: asked, ahead: nil)
        return store(e) ? login : nil
    }

    /// Seals a new password before the vault list is asked, so it is kept when the save gets no answer. Until 10 minutes
    /// from now only the sheet that made it sees it. Nil: no offline vault, or no key or seal.
    static func keepAhead(session s: PassSession, json: String, asked: Bool, vault: String?) -> Ahead? {
        if s.isLocal() { return nil }
        guard let item = decode(json) else { return nil }
        let now = Int64(Date().timeIntervalSince1970 * 1000), until = now + 600_000
        for found in every().reversed() where found.ahead != nil {
            guard let e = open(found, session: s), e.item.password == item.password,
                  sameUser(e.item, item), isSameSite(e.item, item) else { continue }
            guard let kept = files.withLock({ () -> Bool? in
                guard let u = fileURL(found.id), let d = try? Data(contentsOf: u),
                      var f = try? PropertyListDecoder().decode(Stored.self, from: d) else { return nil }
                let waits = f.kept == true || f.submitted == false || (f.ahead ?? 0) <= now
                f.ahead = until; f.kept = waits
                _ = store(f)
                return waits
            }) else { continue }   // it went meanwhile
            return Ahead(id: found.id, vault: found.vault, login: found.login, kept: kept, until: until)
        }
        let id = newId(), login = newId()
        let madeUp = vault == nil
        let v: String, key: String?
        if let vault {
            guard let k = ItemCache.listedKey(s, vault) else { return nil }
            v = vault; key = k
        } else {
            v = newId()
            guard let bytes = try? s.newLocalVault(vaultId: v) else { return nil }
            key = bytes.base64EncodedString()
        }
        guard let blob = try? s.sealItem(vaultId: v, itemId: id, itemJson: json) else { return nil }
        let e = Stored(vault: v, id: id, blob: blob, before: nil, time: item.updated, login: login, began: 0, key: key, submitted: asked, ahead: until)
        guard store(e) else { return nil }
        return Ahead(id: id, vault: v, login: madeUp ? id : login, kept: false, until: until)
    }

    /// The sheet is gone and nothing was saved: the entry goes, but not when another sheet took it over since.
    static func drop(_ a: Ahead) {
        files.withLock {
            guard let u = fileURL(a.id), let d = try? Data(contentsOf: u),
                  let e = try? PropertyListDecoder().decode(Stored.self, from: d), e.ahead == a.until else { return }
            try? FileManager.default.removeItem(at: u)
        }
    }

    /// The sheet is gone after iOS filled the password already: the entry is an ordinary waiting one from now on.
    static func release(_ id: String) {
        files.withLock {
            guard let u = fileURL(id), let d = try? Data(contentsOf: u),
                  var e = try? PropertyListDecoder().decode(Stored.self, from: d) else { return }
            e.ahead = 0
            _ = store(e)
        }
    }

    /// `b` has nothing that `a` lacks.
    private static func holds(_ a: PassItem, _ b: PassItem) -> Bool {
        let values = Set(a.fields.map(\.value))
        return b.fields.allSatisfy { $0.value.isEmpty || values.contains($0.value) } && Set(b.apps.map(\.id)).isSubset(of: a.apps.map(\.id))
            && Set(b.urls.compactMap(Site.host(of:))).isSubset(of: a.urls.compactMap(Site.host(of:)))
            && (b.notes.isEmpty || b.notes == a.notes) && (b.totp?.isEmpty != false || b.totp == a.totp)
    }

    private static func sameUser(_ a: PassItem, _ b: PassItem) -> Bool { (a.username ?? "").caseInsensitiveCompare(b.username ?? "") == .orderedSame }
    private static func shareApp(_ a: PassItem, _ b: PassItem) -> Bool { !Set(a.apps.map(\.id)).isDisjoint(with: b.apps.map(\.id)) }
    /// The same scheme, host and port, or the same app: another port is another service.
    private static func shareAddress(_ a: PassItem, _ b: PassItem) -> Bool {
        shareApp(a, b) || b.urls.compactMap(Site.page(of:)).contains { !Site.needsWebsite(urls: a.urls, page: $0) }
    }
    /// Two captures of one new login: the same password on the same site, for the same user name or while one has none yet.
    private static func isSameSignUp(_ a: PassItem, _ b: PassItem) -> Bool {
        guard a.password == b.password, a.username == nil || b.username == nil || sameUser(a, b) else { return false }
        return isSameSite(a, b)
    }
    /// The same address; for an entry without a website or app the same site.
    private static func isSamePlace(_ a: PassItem, _ entry: PassItem) -> Bool {
        entry.urls.isEmpty && entry.apps.isEmpty ? isSameSite(a, entry) : shareAddress(a, entry)
    }
    private static func isSameSite(_ a: PassItem, _ b: PassItem) -> Bool {
        let x = Set(a.urls.compactMap(Site.host(of:))), y = Set(b.urls.compactMap(Site.host(of:)))
        return !x.isDisjoint(with: y) || shareApp(a, b) || x.isEmpty && y.isEmpty && a.apps.isEmpty && b.apps.isEmpty
    }

    // MARK: fill

    /// `item` (what the vault or the copy has) with the newest password known, for a fill. The login's own is newer only when it is
    /// another one than at the capture and the login was changed after it.
    static func newest(_ item: PassItem, _ waiting: [Entry]) -> PassItem {
        guard let last = waiting.last(where: { $0.item.password != nil }), let field = last.item.passwordField,
              item.password == nil || item.password == last.before?.password || last.stored.time >= item.updated else { return item }
        var out = item
        let at = out.passwordField.flatMap { f in out.fields.firstIndex { $0.id == f.id } }
        if let at { let f = out.fields[at]; out.fields[at] = ItemField(id: f.id, name: f.name, kind: f.kind, value: field.value) } else { out.fields.append(field) }
        if out.username == nil, let user = last.item.userField, !user.value.isEmpty { out.fields.insert(user, at: 0) }
        return out
    }

    // MARK: what the person is told

    /// A password may need a vault of the account that nobody else can read: the last flush found none for one, or the account
    /// has only vaults that others shared with it (from the vault list as the server last gave it, `VaultRowsCache`; an offline
    /// vault keeps none). Never in travel mode, which hides vaults.
    static var needsOwnVault: Bool {
        if travelling { return false }
        if UserDefaults(suiteName: GroupStorage.groupId)?.bool(forKey: noOwnVaultKey) == true { return true }
        struct List: Decodable { struct Vault: Decodable { let role: String }; let vaults: [Vault] }
        guard let u = VaultRowsCache.fileURL, let d = try? Data(contentsOf: u),
              let list = try? JSONDecoder().decode(List.self, from: d), !list.vaults.isEmpty else { return false }
        return !list.vaults.contains { $0.role == "owner" }
    }

    // MARK: leaving the account

    /// What a sign-out says about the kept logins of this account's vaults (those with a copy here); nil when there are none.
    static var signOutNote: String? {
        let own = Set(ItemCache.vaults()), n = Set(all().filter { own.contains($0.vault) }.map(\.login)).count
        if n == 0 { return nil }
        return n == 1 ? String(localized: "1 login is not in your vault yet. It stays locked on this \(BBDevice.word), and Pass saves it when you sign in to this account again.")
            : String(localized: "\(n) logins are not in your vault yet. They stay locked on this \(BBDevice.word), and Pass saves them when you sign in to this account again.")
    }

    // MARK: Go offline

    private static let beforeCopyKey = "unsaved-logins.before-copy"

    /// AutoFill stays in the account until the copy is done: what it kept meanwhile was not sealed for the offline vault, and only the
    /// account opens it. The entries that wait before the copy are written down here, so it can be told however the copy's end was cut off.
    static func copyBegins() { UserDefaults(suiteName: GroupStorage.groupId)?.set(Array(ids()), forKey: beforeCopyKey) }

    /// What the offline vault of that copy says about the entries that came later and that it cannot open; nil when there are none. A
    /// locked session opens nothing, and that says nothing about an entry.
    static func lockedInCopyNote(session s: PassSession) -> String? {
        guard let had = UserDefaults(suiteName: GroupStorage.groupId)?.stringArray(forKey: beforeCopyKey) else { return nil }
        let new = ids().subtracting(had)
        guard !new.isEmpty else { return nil }
        let mine = Set(list(session: s).map(\.id))
        guard s.isUnlocked(), new.subtracting(mine).contains(where: has) else { return nil }
        return String(localized: "A password saved during the copy stays locked on this \(BBDevice.word) until you sign in to your account again.")
    }

    /// The copy failed, or its offline vault is gone or replaced. An account that opens next is asked at once, as after a sign-in.
    static func forgetLockedInCopy() {
        lastFlush = .distantPast
        UserDefaults(suiteName: GroupStorage.groupId)?.removeObject(forKey: beforeCopyKey)
    }

    /// This account's entries of the vaults that are not in `vaults`, opened, for `move`. Asked while the session is still the account's.
    static func outside(_ vaults: [String], session s: PassSession) -> [Entry] {
        list(session: s).filter { !vaults.contains($0.vaultId) && (try? isOurs($0.stored, session: s)) == true }
    }

    /// Seals them for a vault of the session, all of them; false when one could not be. `asNew`: that vault does not have their login, so
    /// those of one login become one new login there (`login`: its id, when it gets another one); else the login itself is there.
    @discardableResult
    static func move(_ entries: [Entry], to vaultId: String, asNew: Bool, login: String? = nil, session s: PassSession) -> Bool {
        var all = true
        for e in entries {
            func seal(_ json: String) -> Data? { try? s.sealItem(vaultId: vaultId, itemId: e.id, itemJson: json) }
            let old = e.stored
            let before = asNew ? nil : e.beforeJson.flatMap(seal)
            guard let blob = seal(e.json), asNew || (before == nil) == (old.before == nil) else { all = false; continue }
            let new = Stored(vault: vaultId, id: old.id, blob: blob, before: before, time: old.time, login: login ?? old.login, began: asNew ? 0 : old.began,
                             key: ItemCache.listedKey(s, vaultId), submitted: old.submitted, ahead: old.ahead)
            if !files.withLock({ !has(old.id) || store(new) }) { all = false }
        }
        return all
    }

    // MARK: into the vault

    /// Writes every entry, when the server is there and takes it. What it refuses stays. Logins the vault has go first and new ones
    /// without a user name last: a suggested password is then found in the login it was submitted for (`taken`), and makes no second one.
    /// `minGap`: for a caller that comes by every few seconds. `waits`: after a flush that is running, not instead of this one.
    /// `only`: a login with a later entry than these is left alone.
    static func flush(session s: PassSession, minGap: TimeInterval = 0, waits: Bool = false, only: Set<String>? = nil) {
        if waits { flushing.lock() } else { guard flushing.try() else { return } }
        defer { flushing.unlock() }
        writeAll(session: s, minGap: minGap, only: only)
    }

    /// Before the offline vault is erased: a flush, and what it left. nil: an entry this session can open still waits, so nothing
    /// may be erased. Else the entries that stay, which are not this vault's.
    static func settle(session s: PassSession) -> Set<String>? {
        flushing.withLock { writeAll(session: s, minGap: 0) }
        let left = ids()   // before the list: an entry that lands in between is not among them, and stops the erase
        return list(session: s).isEmpty ? left : nil
    }

    private static func writeAll(session s: PassSession, minGap: TimeInterval, only: Set<String>? = nil) {
        let g = ItemCache.currentGeneration()
        if all().isEmpty { return ItemCache.unlessCleared(since: g) { markNoOwnVault(false) } }
        guard s.isLocal() || PassKnown.canWrite else { return }
        guard Date().timeIntervalSince(lastFlush) >= minGap, let vaults = try? vaults(s) else { return }
        ItemCache.unlessCleared(since: g) {
            lastFlush = Date()
            markNoOwnVault(false)   // `put` finds out again
        }
        // Before the entries are opened: is a vault that is not listed gone, or hidden? And is there no own vault, or is it hidden?
        // No answer: what was known stays.
        if !vaults.contains(where: { $0.role == "owner" }) || all().contains(where: { e in !vaults.contains { $0.id == e.vault } }) { _ = try? askTravel(s) }
        // The vault has another key since the capture (Turn on sync): the entry gets the one it has now.
        let old = list(session: s).filter { e in
            vaults.contains { $0.id == e.vaultId } && (try? s.openItem(vaultId: e.vaultId, itemId: e.id, envelope: e.stored.blob)) == nil
        }
        for e in old { move([e], to: e.vaultId, asNew: false, session: s) }
        let every = list(session: s), later = Set(every.filter { only?.contains($0.id) == false }.map(\.stored.login))
        let kept = every.filter { !later.contains($0.stored.login) }, named = Set(kept.filter { $0.item.username != nil }.map(\.stored.login))
        func rank(_ e: Entry) -> Int { e.isUpdate ? 0 : named.contains(e.stored.login) ? 1 : 2 }
        var seen = Set<String>()
        // A lock or an ended session in the middle: this try does not count for `minGap`, the next unlock starts at once.
        func isClosed() -> Bool {
            if s.isUnlocked() { return false }
            lastFlush = .distantPast
            return true
        }
        for e in (0...2).flatMap({ r in kept.filter { rank($0) == r } }) where seen.insert(e.vaultId + "/" + e.stored.login).inserted {
            do {
                if rank(e) == 2 { for n in kept where n.stored.login == e.stored.login { if try taken(n, vaults, session: s) { forget(n.id) } } }
                let waits = has(e.id)
                let login = try put(e.stored.login, vaultId: e.vaultId, listed: vaults.contains { $0.id == e.vaultId }, session: s)
                if waits, e.isUpdate { _ = try? URLSessionFetch.sharing { try s.pushItemShares(vaultId: e.vaultId, itemId: login) } }   // for whoever it was shared with
                // Its password was submitted at the capture: that use could not be recorded then. One website: that is the site.
                if waits, let sent = kept.last(where: { $0.vaultId == e.vaultId && $0.login == e.login && $0.stored.submitted == true }),
                   sent.item.urls.count == 1, let host = Site.host(of: sent.item.urls[0]) {
                    var use = LoginUsage(vaultId: e.vaultId)
                    use.record(itemId: login, page: SitePage(host: host, path: ""), at: Date(timeIntervalSince1970: Double(sent.stored.time) / 1000))
                    use.save(session: s, vaultId: e.vaultId)
                }
            } catch { if isClosed() || ItemCache.isOffline(error) || ItemCache.isPlan(error) { return } }
        }
        _ = isClosed()
    }

    /// A login of any vault the account may change was given this password after the capture, and has all the entry has: the form was
    /// submitted for that one. Nothing is written there: others may read that vault.
    private static func taken(_ e: Entry, _ vaults: [VaultInfo], session s: PassSession) throws -> Bool {
        func isIt(_ i: PassItem) -> Bool { i.updated >= e.stored.time && i.password == e.item.password && holds(i, e.item) }
        for v in vaults where v.role != "viewer" {
            for i in try ItemCache.pull(session: s, vaultId: v.id, shown: nil, live: true).items where i.item.updated >= e.stored.time && isSamePlace(i.item, e.item) {
                if try isIt(i.item) || Decode.revisions(try s.itemHistory(vaultId: v.id, itemId: i.id)).contains(where: { isIt($0.item) }) { return true }
            }
        }
        return false
    }

    /// Writes the entries of one login, just captured for this vault. Returns the id of the login that has them; throws while one of them still waits.
    static func write(session s: PassSession, vaultId: String, login: String) throws -> String {
        try flushing.withLock { try put(login, vaultId: vaultId, chosen: true, session: s) }
    }

    /// Each pass reads the login as the vault has it now and writes what is missing; the pass that finds nothing missing is the
    /// proof on which the entries go. `listed`: the account still has that vault. `chosen`: a new login may be made in it as it is;
    /// else only when nobody else can read it.
    private static func put(_ id: String, vaultId: String, listed: Bool = true, chosen: Bool = false, session s: PassSession) throws -> String {
        var login = id
        for _ in 0..<4 {
            let waiting = waiting(session: s, vaultId: vaultId, login: login)
            guard let first = waiting.first, let last = waiting.last(where: { $0.item.password != nil }) ?? waiting.last else { return login }
            // A new login asks both questions about the vault with one pull: is it there, and is it there under another id.
            let fresh = listed && waiting.contains { $0.stored.began == 0 }
            var knownItems: [VaultItem]?
            let read: ItemCache.Row?
            if fresh {
                let l = try ItemCache.look(session: s, vaultId: vaultId, itemId: login)
                read = l.row; knownItems = l.items
            } else {
                read = listed ? try ItemCache.row(session: s, vaultId: vaultId, itemId: login, live: true) : nil
            }
            guard let read, let json = read.json else {
                let gone = !listed || read != nil || !waiting.contains(where: { $0.stored.began == 0 })
                // It was moved: the entries go after it, never back into the vault it left (others may read that one).
                if gone, let there = try vault(with: login, besides: vaultId, session: s) {
                    guard move(waiting, to: there, asNew: false, session: s) else { throw failed }
                    return try put(login, vaultId: there, session: s)
                }
                // The vault has this login under another id: the person saved it again. Asked of the server: after a sign-in there is no copy.
                if listed {
                    if knownItems == nil { knownItems = try ItemCache.pull(session: s, vaultId: vaultId, shown: nil, live: true).items }
                    if let twin = knownItems?.first(where: {
                        $0.id != login && (last.item.username == nil || sameUser($0.item, last.item)) && isSameSignUp($0.item, last.item)
                            && isSamePlace($0.item, last.item)
                    }) {
                        login = twin.id
                        try mark(waiting, login: login, began: twin.item.updated)
                        continue
                    }
                }
                // Travel mode hides vaults: the login can be in one of those, so nothing is known to be gone.
                if gone, try askTravel(s) { throw failed }
                // A new login never goes where others can read it: it goes into the account's first own vault that is not shared.
                // Without one the entries stay.
                // For a login that is gone, one new login for all of them. Its id is the first entry's, so the app and AutoFill take the same.
                let id = !gone ? login : first.id == login ? newId() : first.id
                if try gone || !chosen && !isPrivate(vaultId, session: s) {
                    guard let own = try vaults(s).first(where: { try $0.role == "owner" && isPrivate($0.id, session: s) })?.id else {
                        let g = ItemCache.currentGeneration()
                        if try !askTravel(s) { ItemCache.unlessCleared(since: g) { markNoOwnVault(true) } }   // a hidden vault is not a missing one
                        throw failed
                    }
                    if own != vaultId {
                        guard try waiting.allSatisfy({ try isOurs($0.stored, session: s) }), move(waiting, to: own, asNew: true, login: id, session: s) else { throw failed }
                        return try put(id, vaultId: own, chosen: true, session: s)
                    }
                }
                if gone {
                    login = id
                    try mark(waiting, login: login, began: 0)
                }
                let made = try s.saveItemMerged(vaultId: vaultId, itemId: login, itemJson: first.json)
                ItemCache.put(session: s, vaultId: vaultId, itemId: login, json: made.itemJson, revision: made.revision)
                continue
            }
            guard let now = decode(json) else { throw PassFfiError.Failed(message: "bad format: item") }
            // Newest first, the login as it is now included. The history is read only when it can say something: with
            // one entry waiting, and nobody changed the login
            // after the form was sent (its `updated` is not later than the capture).
            let known: [PassItem]
            if waiting.count == 1, now.updated <= last.stored.time {
                known = [now]
            } else {
                known = [now] + (try Decode.revisions(try s.itemHistory(vaultId: vaultId, itemId: login))).map(\.item)
            }
            let had = Set(known.compactMap(\.password)), mine = Set(waiting.map(\.item.password))
            let began = waiting.compactMap(\.stored.began).min() ?? now.updated
            // The login's own password is the newest one a flush did not put there. It stays when another device set it after the
            // last capture: by the revision that brought it, not by a later note or passkey. A flush dates what it writes at the last
            // capture or just after the login as it found it (`item`): the same password with a later date is another device's.
            var newest = last.item.password ?? now.password
            var rest = known[...]
            while let own = rest.first?.password {
                let run = rest.prefix { $0.password == own }, since = run.last?.updated ?? 0
                rest = rest.dropFirst(run.count)
                // `began` is of the first try: another device may have changed the login since, and a flush that was cut off wrote over that.
                let flushed = max(last.stored.time, rest.first?.updated ?? began) + 100
                if mine.contains(own), since > began, since <= flushed { continue }
                if !(rest.isEmpty && own == last.before?.password), since > last.stored.time { newest = own }
                break
            }
            // The others first, oldest first: each goes into the history when the next one is written.
            var steps: [String] = []
            for p in waiting.compactMap(\.item.password) where p != newest && !had.contains(p) && !steps.contains(p) { steps.append(p) }
            if let newest, (steps.last ?? now.password) != newest || steps.isEmpty { steps.append(newest) }
            var at = json, wrote = false, revision = read.revision
            // The session holds the vault's copy first, so it knows the item's key and reads no whole vault.
            if !steps.isEmpty { ItemCache.hold(session: s, vaultId: vaultId) }
            for p in steps {
                guard let next = item(at, with: p, waiting) else { continue }
                if !wrote { try mark(waiting, login: login, began: began); wrote = true }
                // The first step is based on the revision the login was read at, each next one on the step before.
                let saved = try s.saveItemEdit(vaultId: vaultId, itemId: login, itemJson: next, baseJson: at, baseRevision: revision)
                at = saved.itemJson; revision = saved.revision
            }
            ItemCache.put(session: s, vaultId: vaultId, itemId: login, json: at, revision: revision)
            if wrote { continue }
            let proven = waiting.filter { $0.item.password.map(had.contains) ?? true }
            proven.forEach { forget($0.id) }
            if proven.count == waiting.count { return login }
            break
        }
        throw PassFfiError.Conflict(currentRevision: 0)
    }

    /// The account's vaults as the server lists them now; throws when it gave no answer (the crate then lists the kept rows).
    private static func vaults(_ s: PassSession) throws -> [VaultInfo] {
        let list = try Decode.vaults(try s.listVaults())
        guard try s.isLocal() || s.vaultRowsExport() != nil else { throw FetchError.Network(message: "offline") }
        return list
    }

    /// The account's other vault that has this login now. Throws when one of them gave no answer: nothing is known then.
    private static func vault(with login: String, besides vaultId: String, session s: PassSession) throws -> String? {
        try vaults(s).first { v in
            try v.id != vaultId && ItemCache.row(session: s, vaultId: v.id, itemId: login, live: true)?.json != nil
        }?.id
    }

    /// Nobody else can read the vault, and nobody is invited to it. Throws when the server gave no answer.
    private static func isPrivate(_ vaultId: String, session s: PassSession) throws -> Bool {
        if try s.isLocal() { return true }
        return try Decode.members(try s.members(vaultId: vaultId)).count == 1 && Decode.invites(try s.vaultInvites(vaultId: vaultId)).isEmpty
    }

    /// Travel mode as the server last told it, kept for the lists that are made without the server.
    private static var travelling: Bool { UserDefaults(suiteName: GroupStorage.groupId)?.bool(forKey: travelKey) == true }
    private static let travelKey = "unsaved-logins.travelling"
    /// A flush gave up on an entry because the account has no vault that is not shared.
    private static let noOwnVaultKey = "unsaved-logins.no-own-vault"
    private static func markNoOwnVault(_ on: Bool) { UserDefaults(suiteName: GroupStorage.groupId)?.set(on, forKey: noOwnVaultKey) }
    /// Asks the server and keeps the answer. The offline vault has no travel mode.
    private static func askTravel(_ s: PassSession) throws -> Bool {
        if s.isLocal() { return false }
        let g = ItemCache.currentGeneration(), on = try s.travelState()
        ItemCache.unlessCleared(since: g) { noteTravel(on) }
        return on
    }
    /// The server just listed these vaults, none of them the account's own: is one hidden? Asked while there is a network, because
    /// `needsOwnVault` is read without one, also when nothing waited yet. No answer: what was known stays.
    /// Nobody waits for it: asked on its own, past the session, whose lock would hold up the list, a pick and a lock. `token`: of the
    /// account that got the list. An answer after a sign-out, or after a newer word (`noteTravel`), is dropped.
    static func learnTravel(_ vaults: [VaultInfo], fetch: any HttpFetch, token: String?) {
        guard let token, !vaults.isEmpty, !vaults.contains(where: { $0.role == "owner" }) else { return }
        let g = ItemCache.currentGeneration(), n = telling.withLock { () -> Int in asked += 1; return asked }
        DispatchQueue.global(qos: .utility).async {
            guard let r = try? fetch.request(method: "GET", path: "/v1/pass/settings", body: nil, token: token), (200..<300).contains(r.status),
                  let o = (try? JSONSerialization.jsonObject(with: Data(r.body.utf8))) as? [String: Any],
                  let on = ["travel_mode", "travel", "travel_on"].compactMap({ o[$0] as? Bool }).first else { return }   // as the core reads it
            ItemCache.unlessCleared(since: g) { noteTravel(on, since: n) }
        }
    }
    private static let telling = NSLock()
    /// Requests sent, and the newest one whose answer is kept (or that was sent before a newer word).
    nonisolated(unsafe) private static var asked = 0
    nonisolated(unsafe) private static var told = 0
    /// The server just told it, or took it, for the account that is open.
    static func noteTravel(_ on: Bool) { noteTravel(on, since: nil) }
    private static func noteTravel(_ on: Bool, since n: Int?) {
        telling.withLock {
            if let n, n <= told { return }
            told = n ?? asked
            UserDefaults(suiteName: GroupStorage.groupId)?.set(on, forKey: travelKey)
        }
    }
    /// What was learned of the account goes with it (`ItemCache.clear`, which holds its lock here), and the next one's first flush
    /// asks at once: until then nothing hides an entry of a vault that travel mode hides.
    fileprivate static func forgetAccount() {
        lastFlush = .distantPast
        let d = UserDefaults(suiteName: GroupStorage.groupId)
        d?.removeObject(forKey: travelKey); d?.removeObject(forKey: noOwnVaultKey)
    }

    /// This account captured it. Another member of a shared vault can open it too when they sign in on this iPhone, but must not
    /// take it into a vault of their own. An entry of an earlier build does not say whose it is: it is ours when nobody else can
    /// read its vault.
    private static func isOurs(_ e: Stored, session s: PassSession) throws -> Bool {
        guard let k = e.key else { return try isPrivate(e.vault, session: s) }
        return (try? s.openItemWithKey(vaultId: e.vault, wrappedKey: k, itemId: e.id, envelope: e.blob)) != nil
    }

    private static var failed: PassFfiError { .Failed(message: String(localized: "Something went wrong.")) }

    /// Before the first write: where the entries go.
    private static func mark(_ waiting: [Entry], login: String, began: Int64) throws {
        for var e in waiting.map(\.stored) where e.login != login || e.began == nil {
            e.login = login; e.began = began
            guard files.withLock({ !has(e.id) || store(e) }) else { throw failed }
        }
    }

    /// Puts into a login what the form of a new one held besides user name and password: note and code where it has none (else they
    /// become a field of their own), and the extra fields. Nothing the login has is changed.
    static func add(_ typed: String, to item: inout [String: Any]) {
        guard let new = raw(typed), let form = decode(typed) else { return }
        var fields = item["fields"] as? [[String: Any]] ?? []
        for (key, name, kind) in [("notes", String(localized: "Notes"), "text"), ("totp", String(localized: "One-time code"), "hidden")] {
            guard let value = new[key] as? String, !value.isEmpty, item[key] as? String != value else { continue }
            if (item[key] as? String ?? "").isEmpty { item[key] = value } else { fields.append(["id": newId(), "name": name, "kind": kind, "value": value]) }
        }
        let own = [form.passwordField?.id, form.userField?.id], had = Set(fields.compactMap { $0["id"] as? String })
        for f in new["fields"] as? [[String: Any]] ?? [] {
            guard let id = f["id"] as? String, !own.contains(id), !had.contains(id), (f["value"] as? String)?.isEmpty == false else { continue }
            fields.append(f)
        }
        item["fields"] = fields
    }

    /// The vault's item with `password` in its one password field, and what it lacks of the entries: the user name, their
    /// websites and, from a new login, what the person filled in with it. nil: it has all that.
    private static func item(_ json: String, with password: String, _ waiting: [Entry]) -> String? {
        guard var out = raw(json), let now = decode(json) else { return nil }
        var fields = out["fields"] as? [[String: Any]] ?? [], changed = false
        func at(_ f: ItemField?) -> Int? { f.flatMap { f in fields.firstIndex { $0["id"] as? String == f.id } } }
        func set(_ i: Int?, _ name: String, _ kind: String, _ value: String) {
            if let i { fields[i]["value"] = value } else { fields.append(["id": newId(), "name": name, "kind": kind, "value": value]) }
            changed = true
        }
        if now.password != password { set(at(now.passwordField), "password", "hidden", password) }
        if now.username == nil, let user = waiting.compactMap(\.item.username).last { set(at(now.userField), "username", "text", user) }
        var urls = now.urls
        for e in waiting { urls += e.item.urls.filter { !urls.contains($0) && e.before?.urls.contains($0) != true } }
        if urls != now.urls { out["urls"] = urls; changed = true }
        func isEmpty(_ v: Any?) -> Bool { v == nil || v is NSNull || v as? String == "" || (v as? [Any])?.isEmpty == true }
        for e in waiting where e.before == nil {
            guard let new = raw(e.json) else { continue }
            for k in ["notes", "totp", "apps"] where isEmpty(out[k]) && !isEmpty(new[k]) { out[k] = new[k]; changed = true }
            let own = [e.item.passwordField?.id, e.item.userField?.id]
            for f in new["fields"] as? [[String: Any]] ?? [] where !isEmpty(f["value"]) && !own.contains(f["id"] as? String)
                && !fields.contains(where: { $0["id"] as? String == f["id"] as? String }) { fields.append(f); changed = true }
        }
        // From a change of a login: only what the person added to it in the form (`add`).
        for e in waiting where e.before != nil {
            guard let new = raw(e.json), let was = e.beforeJson.flatMap(raw) else { continue }
            for k in ["notes", "totp"] where isEmpty(out[k]) && isEmpty(was[k]) && !isEmpty(new[k]) { out[k] = new[k]; changed = true }
            let old = Set((was["fields"] as? [[String: Any]] ?? []).compactMap { $0["id"] as? String })
            let own = [e.item.passwordField?.id, e.item.userField?.id]
            for f in new["fields"] as? [[String: Any]] ?? [] {
                guard let id = f["id"] as? String, !old.contains(id), !own.contains(id), !isEmpty(f["value"]),
                      !fields.contains(where: { $0["id"] as? String == id }) else { continue }
                fields.append(f); changed = true
            }
        }
        guard changed else { return nil }
        out["fields"] = fields
        out["updated"] = max(waiting.last?.stored.time ?? 0, now.updated + 1)
        return (try? JSONSerialization.data(withJSONObject: out, options: [.withoutEscapingSlashes])).flatMap { String(data: $0, encoding: .utf8) }
    }
}
