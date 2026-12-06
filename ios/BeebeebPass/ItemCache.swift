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
    }

    /// The result of `pull`. `persist()` writes the cache; call it after the list is on screen.
    struct Pulled: @unchecked Sendable {
        let revision: UInt64
        let items: [VaultItem]
        /// False when `items` is the list that was passed in as `shown` (the server had nothing new).
        let changed: Bool
        fileprivate let write: @Sendable () -> Void
        func persist() { write() }
    }

    private struct Stored: Codable {
        var v = 1
        let vault: String
        var revision: UInt64
        var ids: [String]
        var blobs: [Data]
    }

    /// The cache directory; tests point it at a scratch directory.
    nonisolated(unsafe) static var root: URL? = FileManager.default
        .containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId)?
        .appendingPathComponent("item-cache", isDirectory: true)

    private static let gate = NSLock()
    /// Bumped by `clear()`: a write that started before a sign-out is dropped.
    nonisolated(unsafe) private static var generation = 0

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
        generation += 1
        if let root { try? FileManager.default.removeItem(at: root) }
    }

    // MARK: pull

    /// The vault's list as the server has it now. With a cache (or the list `shown` from `load`), only the rows since
    /// its revision are pulled and its changes and tombstones are applied; without one, everything is pulled.
    static func pull(session s: PassSession, vaultId: String, shown: (revision: UInt64, items: [VaultItem])?) throws -> Pulled {
        let g = currentGeneration()
        if let base = shown ?? load(session: s, vaultId: vaultId) {
            let json = try s.pullItems(vaultId: vaultId, since: base.revision)
            let d = try rows(json)
            if d.rows.isEmpty { return Pulled(revision: base.revision, items: base.items, changed: shown == nil, write: {}) }
            let items = merge(base.items, changed: Set(d.rows.map(\.id)), live: try Decode.items(json, vault: vaultId))
            return Pulled(revision: d.revision, items: items, changed: true) {
                update(session: s, vaultId: vaultId, from: base.revision, to: d.revision, rows: d.rows, generation: g)
            }
        }
        return try full(session: s, vaultId: vaultId, cache: true, generation: g)
    }

    /// Everything, with no cache read. `cache: false` (the offline vault, whose store is already on this iPhone) also writes none.
    static func full(session s: PassSession, vaultId: String, cache: Bool) throws -> Pulled {
        try full(session: s, vaultId: vaultId, cache: cache, generation: currentGeneration())
    }

    private static func full(session s: PassSession, vaultId: String, cache: Bool, generation g: Int) throws -> Pulled {
        let json = try s.pullItems(vaultId: vaultId, since: 0)
        let items = sorted(try Decode.items(json, vault: vaultId))
        return Pulled(revision: (try? revision(json)) ?? 0, items: items, changed: true) {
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
            return Row(id: id, deleted: deleted, json: item)
        }
        return ((o["revision"] as? NSNumber)?.uint64Value ?? 0, rows)
    }

    private struct RevisionOnly: Decodable { let revision: UInt64 }
    private static func revision(_ json: String) throws -> UInt64 {
        try JSONDecoder().decode(RevisionOnly.self, from: Data(json.utf8)).revision
    }

    // MARK: file

    private static func currentGeneration() -> Int { gate.lock(); defer { gate.unlock() }; return generation }

    private static func isId(_ s: String) -> Bool {
        !s.isEmpty && s.utf8.allSatisfy { ($0 >= 48 && $0 <= 57) || ($0 >= 65 && $0 <= 90) || ($0 >= 97 && $0 <= 122) || $0 == 45 }
    }

    static func fileURL(_ vaultId: String) -> URL? {
        guard isId(vaultId) else { return nil }
        return root?.appendingPathComponent(vaultId + ".cache")
    }

    private static func read(_ vaultId: String) -> Stored? {
        guard let u = fileURL(vaultId), let data = try? Data(contentsOf: u),
              let st = try? PropertyListDecoder().decode(Stored.self, from: data),
              st.v == 1, st.vault == vaultId, st.ids.count == st.blobs.count, st.ids.allSatisfy(isId) else { return nil }
        return st
    }

    /// Opens every sealed item and decodes the list like a pull reply. Throws when one item does not open (foreign key, locked session).
    private static func open(_ st: Stored, session s: PassSession) throws -> [VaultItem] {
        var json = "{\"items\":["
        for (i, id) in st.ids.enumerated() {
            let item = try s.openItem(vaultId: st.vault, itemId: id, envelope: st.blobs[i])
            if i > 0 { json += "," }
            json += "{\"id\":\"\(id)\",\"deleted\":false,\"item\":\(item)}"
        }
        json += "]}"
        return sorted(try Decode.items(json, vault: st.vault))
    }

    private static func save(session s: PassSession, vaultId: String, revision: UInt64, rows: [Row], generation g: Int) {
        var st = Stored(vault: vaultId, revision: revision, ids: [], blobs: [])
        for r in rows where !r.deleted {
            guard let j = r.json, isId(r.id), let sealed = try? s.sealItem(vaultId: vaultId, itemId: r.id, itemJson: j) else { return }
            st.ids.append(r.id); st.blobs.append(sealed)
        }
        write(st, generation: g)
    }

    /// Applies a later pull to the file: seals the changed rows, drops the tombstones. Skipped when the file is not at `from` any more.
    private static func update(session s: PassSession, vaultId: String, from: UInt64, to: UInt64, rows: [Row], generation g: Int) {
        guard var st = read(vaultId), st.revision == from else { return }
        var at: [String: Int] = [:]
        for (i, id) in st.ids.enumerated() { at[id] = i }
        var gone = Set<Int>()
        for r in rows {
            if r.deleted || r.json == nil {
                if let i = at[r.id] { gone.insert(i) }
                continue
            }
            guard let j = r.json, isId(r.id), let sealed = try? s.sealItem(vaultId: vaultId, itemId: r.id, itemJson: j) else { return }
            if let i = at[r.id] { st.blobs[i] = sealed; gone.remove(i) } else { at[r.id] = st.ids.count; st.ids.append(r.id); st.blobs.append(sealed) }
        }
        if !gone.isEmpty {
            st.ids = st.ids.enumerated().filter { !gone.contains($0.offset) }.map(\.element)
            st.blobs = st.blobs.enumerated().filter { !gone.contains($0.offset) }.map(\.element)
        }
        st.revision = to
        write(st, generation: g)
    }

    private static func write(_ st: Stored, generation g: Int) {
        let enc = PropertyListEncoder(); enc.outputFormat = .binary
        guard let u = fileURL(st.vault), let root, let data = try? enc.encode(st) else { return }
        gate.lock(); defer { gate.unlock() }
        guard g == generation else { return }   // a sign-out came in between
        let fm = FileManager.default
        if !fm.fileExists(atPath: root.path) {
            try? fm.createDirectory(at: root, withIntermediateDirectories: true,
                                    attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
            var dir = root, v = URLResourceValues(); v.isExcludedFromBackup = true   // a cache: the server has the items
            try? dir.setResourceValues(v)
        }
        try? data.write(to: u, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
