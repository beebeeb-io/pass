import Foundation
import SwiftUI

/// Which vaults Home and Search show: all of them, or one (the account menu's SHOW section). Kept in UserDefaults.
enum VaultScope: Hashable, Codable {
    case all
    case vault(String)
}

/// What a VaultListView lists: the selected vault (the Vault list as today), or every vault, optionally one item type.
enum ListScope: Hashable {
    case selectedVault
    case allVaults(type: String?)
}

/// Every listed vault's items in memory while unlocked, for Home, Vaults, Search and Health (pass-ios-design-1pw).
/// Decrypted items live here only between an unlock and the next lock or sign-out: `clear()` drops them (AppModel's
/// `lock()` and `signOut()` call it), and a refresh that ends after a clear or on another session publishes nothing.
@MainActor
final class VaultIndex: ObservableObject {
    static let shared = VaultIndex()

    @Published private(set) var all: [VaultItem] = []
    @Published private(set) var vaults: [VaultInfo] = []
    /// The account-menu vault filter. In memory only: every cold start begins at "All vaults".
    @Published var scope: VaultScope = .all
    @Published private(set) var loading = false
    /// True once a refresh pass has finished since the last clear (pass-ios-items-autofill 20). "No items" may show only then:
    /// before it, an empty `all` means "not read yet", and Home, Search and Vaults show a skeleton instead.
    @Published private(set) var loaded = false

    /// Per vault: the list and the revision it was pulled at, so the next refresh pulls only the rows since.
    private var held: [String: Held] = [:]
    /// Item id -> folded search text (title, user name, URLs, tags, notes, visible fields), prepared once per refresh.
    private var texts: [String: String] = [:]
    /// Bumped by `clear()`: a refresh that began before it publishes nothing.
    private var generation = 0
    private var running = false
    private var again = false

    struct Held: @unchecked Sendable {
        let revision: UInt64
        let items: [VaultItem]
    }

    /// What one refresh built off the main actor.
    struct Built: @unchecked Sendable {
        let vaults: [VaultInfo]
        let held: [String: Held]
        let all: [VaultItem]
        let texts: [String: String]
        /// Set off the main actor: the list and the vaults are what is on screen already, so publishing them would only re-diff every list.
        var sameAll = false, sameVaults = false
    }

    init() { UserDefaults.standard.removeObject(forKey: Self.legacyScopeKey) }

    // MARK: refresh and clear

    /// Reads every listed vault through ItemCache, only the rows since what this index holds, off the main actor.
    /// Never on a locked session. Calls that come in while one runs fold into one more pass after it.
    func refresh(app: AppModel) async {
        if running { again = true; return }
        running = true
        defer { running = false }
        repeat {
            again = false
            await Perf.time("index.refreshOnce") { await refreshOnce(app: app) }
        } while again
    }

    private func refreshOnce(app: AppModel) async {
        guard Self.canRefresh(stage: app.stage) else { return }
        let s = app.session, list = app.vaults, cached = !app.localUnlocked, gen = generation, have = held, shownAll = all, shownVaults = vaults
        guard !list.isEmpty else { publish(Built(vaults: [], held: [:], all: [], texts: [:])); loaded = true; return }
        loading = true
        let built: Built? = await Task.detached(priority: .utility) { () -> Built? in
            var next: [String: Held] = [:]
            for v in list {
                let shown = have[v.id].map { (revision: $0.revision, items: $0.items) }
                do {
                    let p: ItemCache.Pulled
                    if cached { p = try ItemCache.pull(session: s, vaultId: v.id, shown: shown) }
                    else if let shown {
                        // The offline vault keeps no cache file: pull since what is held and merge here.
                        let json = try s.pullItems(vaultId: v.id, since: shown.revision)
                        let d = try ItemCache.rows(json)
                        if d.rows.isEmpty { next[v.id] = Held(revision: shown.revision, items: shown.items); continue }
                        let items = ItemCache.merge(shown.items, changed: Set(d.rows.map(\.id)), live: try Decode.items(json, vault: v.id))
                        next[v.id] = Held(revision: d.revision, items: items); continue
                    } else { p = try ItemCache.full(session: s, vaultId: v.id, cache: false) }
                    if cached { p.persist() }
                    next[v.id] = Held(revision: p.revision, items: p.items)
                } catch {
                    // A vault that does not answer keeps what was held (or stays out); a locked session ends the pass.
                    if let h = have[v.id] { next[v.id] = h }
                }
            }
            var b = VaultIndex.build(vaults: list, held: next)
            b.sameAll = b.all == shownAll; b.sameVaults = b.vaults == shownVaults
            return b
        }.value
        loading = false
        if gen == generation { loaded = true }
        guard let built, gen == generation, app.session === s, Self.canRefresh(stage: app.stage) else { return }
        publish(built)
    }

    /// Drops every decrypted item and search text. Called by lock and sign-out.
    func forgetHeld() { held = [:] }

    /// Drops the vaults that are not in `ids` at once (travel mode hides a vault, or it was left), without a pull.
    /// A refresh that is running ends without publishing, because `generation` moved.
    func keepOnly(_ ids: Set<String>) {
        guard held.keys.contains(where: { !ids.contains($0) }) || vaults.contains(where: { !ids.contains($0.id) }) else { return }
        generation += 1
        let left = vaults.filter { ids.contains($0.id) }
        let kept = held.filter { ids.contains($0.key) }
        publish(Self.build(vaults: left, held: kept))
        if self === VaultIndex.shared { SharedItems.shared.clear() }   // travel mode hides items shared one by one too: read again at the next search
        if running { again = true }
    }
    func clear() {
        generation += 1
        all = []; vaults = []; held = [:]; texts = [:]; loading = false; loaded = false
        if self === VaultIndex.shared { SharedItems.shared.clear() }
    }

    /// Refresh only on an unlocked app (or the offline create, whose first load runs before the stage turns unlocked).
    nonisolated static func canRefresh(stage: Stage) -> Bool {
        switch stage {
        case .unlocked, .localSetup, .faceIdOffer, .autofillOffer: return true
        default: return false
        }
    }

    /// The merged, title-sorted list and the search texts of a set of vault lists. Pure; runs off the main actor.
    nonisolated static func build(vaults: [VaultInfo], held: [String: Held]) -> Built {
        var items: [VaultItem] = []
        for v in vaults { items += held[v.id]?.items ?? [] }
        let sorted = ItemCache.sorted(items)
        var texts: [String: String] = [:]
        texts.reserveCapacity(sorted.count)
        for r in sorted { texts[r.id] = searchText(r.item) }
        return Built(vaults: vaults, held: held, all: sorted, texts: texts)
    }

    /// Puts a built index on screen.
    func publish(_ b: Built) {
        held = b.held; texts = b.texts
        if !b.sameVaults { vaults = b.vaults }
        if !b.sameAll { all = b.all }
    }

    // MARK: reads

    /// The scope as the lists read it: every vault when the picked one is not listed (hidden, left, or of another account).
    var listedScope: VaultScope {
        if case .vault(let id) = scope, !vaults.contains(where: { $0.id == id }) { return .all }
        return scope
    }

    /// The items of the scope: every vault, or the one picked (every vault when that one is not listed any more).
    var inScope: [VaultItem] { items(in: scope) }

    func count(vault: String) -> Int { held[vault]?.items.count ?? 0 }

    func typeCounts(_ scope: VaultScope) -> [String: Int] {
        var out: [String: Int] = [:]
        for r in items(in: scope) {
            out[r.item.type, default: 0] += 1
        }
        // "passkey" is the filter key, not only a type: items with passkeys count too, once (the chip and the token agree).
        out["passkey"] = items(in: scope).filter { $0.item.hasPasskey }.count
        return out
    }

    /// The favorite items of the scope, by title.
    var favorites: [VaultItem] { inScope.filter { $0.item.favorite } }

    /// The newest items of the scope by creation time.
    func recentlyAdded(limit: Int) -> [VaultItem] {
        Array(inScope.sorted { $0.item.created > $1.item.created }.prefix(max(limit, 0)))
    }

    func item(id: String) -> VaultItem? { all.first { $0.id == id } }

    func vault(of row: VaultItem) -> VaultInfo? { vaults.first { $0.id == row.vaultId } }

    /// Items of the scope whose title, user name, URLs or tags hold every word of the query (case and accent blind),
    /// of the given types (empty = every type), with a one-time code when `hasCode`. An empty query matches all.
    func search(_ query: String, types: Set<String>, hasCode: Bool) -> [VaultItem] {
        hits(query, types: types, hasCode: hasCode).map(\.row)
    }

    /// One search result: the item, its rank tier (0 title, website host incl. port, user name or email; 1 the rest of a website,
    /// path and query; 2 tags, notes and other fields) and, for tier 2, the name of the field that matched.
    struct Hit { let row: VaultItem; let tier: Int; let via: String? }

    /// `search` with the rank: tier 0 first, then 1, then 2, each in the list's own (title) order.
    func hits(_ query: String, types: Set<String>, hasCode: Bool) -> [Hit] {
        let words = Self.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        var out: [Hit] = []
        for r in inScope {
            if !types.isEmpty, !types.contains(r.item.type), !(types.contains("passkey") && r.item.hasPasskey) { continue }
            if hasCode, (r.item.totp ?? "").isEmpty { continue }
            if words.isEmpty { out.append(Hit(row: r, tier: 0, via: nil)); continue }
            let text = texts[r.id] ?? Self.searchText(r.item)
            guard words.allSatisfy({ text.contains($0) }) else { continue }
            let (tier, via) = Self.rank(r.item, words: words)
            out.append(Hit(row: r, tier: tier, via: via))
        }
        return out.enumerated().sorted { ($0.element.tier, $0.offset) < ($1.element.tier, $1.offset) }.map(\.element)
    }

    nonisolated static func hostPort(_ url: String) -> String? { SiteText.hostPort(url) }
    nonisolated static func splitSite(_ url: String) -> (String, String) { SiteText.split(url) }

    /// The tier of an item whose texts hold every word (see `Hit`).
    nonisolated static func rank(_ it: PassItem, words: [String]) -> (Int, String?) {
        let sites = it.urls.map(splitSite)
        let head = fold(([it.title, it.username ?? "", it.field("email") ?? ""] + sites.map(\.0)).joined(separator: "\n"))
        if words.allSatisfy({ head.contains($0) }) { return (0, nil) }
        let site = fold(([head] + sites.map(\.1)).joined(separator: "\n"))
        if words.allSatisfy({ site.contains($0) }) { return (1, nil) }
        // Tier 2: name the first source that holds a word the website, title and user name do not.
        let rest = words.filter { !site.contains($0) }
        let sources: [(String, String)] = [(String(localized: "Notes"), it.notes), (String(localized: "Tags"), it.tags.joined(separator: " "))]
            + it.fields.filter { $0.kind != "hidden" }.map { ($0.name, $0.value) }
        let via = sources.first { s in rest.contains { fold(s.1).contains($0) } }?.0
        return (2, via)
    }

    private func items(in scope: VaultScope) -> [VaultItem] {
        switch scope {
        case .all: return all
        case .vault(let id):
            guard vaults.contains(where: { $0.id == id }) else { return all }
            return all.filter { $0.vaultId == id }
        }
    }

    nonisolated static func searchText(_ it: PassItem) -> String {
        fold(([it.title, it.username ?? "", it.field("email") ?? "", it.notes] + it.urls + it.tags + it.fields.filter { $0.kind != "hidden" }.map(\.value)).joined(separator: "\n"))
    }

    nonisolated static func fold(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
    }

    /// The scope used to be stored across launches; the old value is dropped.
    private static let legacyScopeKey = "vault-scope"
}

extension AppModel {
    /// Where something new goes when the person picked no vault: the selected one when it is their own (opening a shared item selects
    /// its vault), else the first of their own. Never somebody else's.
    var ownVaultId: String? { (selected?.isOwn == true ? selected : vaults.first(where: \.isOwn))?.id }

    /// Makes the row's vault the selected one (and loads it) when it is not. ItemView, the editor and sharing read
    /// `selected`, so an item opened from Home, Search, Health or All items goes through this first.
    /// `focus` without waiting: the vault is selected now and its list loads in the background.
    func focusNow(vaultOf row: VaultItem) {
        guard selected?.id != row.vaultId else { return }
        guard let v = vaults.first(where: { $0.id == row.vaultId }) ?? VaultIndex.shared.vault(of: row) else { return }
        selected = v
        Task { await loadItems() }
    }

    func focus(vaultOf row: VaultItem) async {
        guard selected?.id != row.vaultId else { return }
        guard let v = vaults.first(where: { $0.id == row.vaultId }) ?? VaultIndex.shared.vault(of: row) else { return }
        selected = v
        await loadItems()
    }
}
