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
    /// Per vault: the revision the index holds now, for the live socket, push and QuickType.
    @Published private(set) var revisions: [String: UInt64] = [:]

    /// Per vault: the list and the revision it was pulled at, so the next refresh pulls only the rows since.
    private var held: [String: Held] = [:]
    /// Lists `loadItems` just pulled (`note`): the next pass uses them instead of a second request while not older.
    private var fresh: [String: Held] = [:]
    /// Item id -> folded search text (title, user name, URLs, tags, notes, visible fields), prepared once per refresh.
    private var texts: [String: String] = [:]
    /// Item id -> folded title, user name, email and website hosts (tier 0), and with website paths (tier 0 and 1).
    private var heads: [String: String] = [:]
    private var sites: [String: String] = [:]
    /// Item id -> the row this iPhone wrote (saved, or nil when trashed) at the vault's revision, until a pull reaches it.
    private var own: [String: (vault: String, revision: UInt64, item: VaultItem?)] = [:]
    /// Bumped by `clear()`: a refresh that began before it publishes nothing.
    private var generation = 0
    private var running: Task<Void, Never>?
    /// The run that owns `running`: `clear()` lets go of an old one.
    private var runId = 0
    private var again = false

    struct Held: @unchecked Sendable {
        let revision: UInt64
        let items: [VaultItem]
        let reached: UInt64
        init(revision: UInt64, items: [VaultItem], reached: UInt64 = 0) { self.revision = revision; self.items = items; self.reached = max(revision, reached) }
    }

    /// What one refresh built off the main actor.
    struct Built: @unchecked Sendable {
        let vaults: [VaultInfo]
        let held: [String: Held]
        let all: [VaultItem]
        let texts: [String: String]
        let heads: [String: String]
        let sites: [String: String]
        /// Set off the main actor: the list and the vaults are what is on screen already, so publishing them would only re-diff every list.
        var sameAll = false, sameVaults = false
    }

    init() { UserDefaults.standard.removeObject(forKey: Self.legacyScopeKey) }

    // MARK: refresh and clear

    /// Reads every listed vault through ItemCache, only the rows since what this index holds, off the main actor.
    /// Never on a locked session. Calls that come in while one runs fold into one more pass after it.
    func refresh(app: AppModel) async {
        if let t = running { again = true; await t.value; return }
        runId += 1
        let mine = runId
        let t = Task {
            while runId == mine {
                again = false
                await Perf.time("index.refreshOnce") { await refreshOnce(app: app) }
                if !again { break }
            }
            if runId == mine { running = nil }
        }
        running = t
        await t.value
    }

    /// Fills Home, Vaults and Search from the copies kept on this iPhone, with no request: the kept list right after an unlock.
    /// Only when nothing is held and nothing runs; while it runs it is the running task, so a refresh folds in behind it.
    /// Publishes only the vaults that had a copy, and only while `generation` and the session are the same; `loaded` only when every vault had one.
    func seed(app: AppModel, vaults list: [VaultInfo], first: (vault: String, revision: UInt64, items: [VaultItem])?) async {
        guard held.isEmpty, running == nil else { return }
        let s = app.session, gen = generation
        runId += 1
        let mine = runId
        let task = Task {
            let built: (Built, Bool) = await Task.detached(priority: .utility) { () -> (Built, Bool) in
                var next: [String: Held] = [:]
                var have = 0
                for v in list {
                    if let f = first, f.vault == v.id { next[v.id] = Held(revision: f.revision, items: f.items); have += 1; continue }
                    if let c = ItemCache.load(session: s, vaultId: v.id) { next[v.id] = Held(revision: c.revision, items: c.items); have += 1 }
                }
                let present = list.filter { next[$0.id] != nil }
                return (VaultIndex.build(vaults: present, held: next), have == list.count)
            }.value
            if gen == generation, app.session === s {
                publish(built.0)
                if built.1 { loaded = true }
            }
            while again, runId == mine {
                again = false
                await Perf.time("index.refreshOnce") { await refreshOnce(app: app) }
            }
            if runId == mine { running = nil }
        }
        running = task
        await task.value
    }

    private func refreshOnce(app: AppModel) async {
        guard Self.canRefresh(stage: app.stage) else { return }
        let s = app.session, list = app.vaults, cached = !app.localUnlocked, gen = generation, have = held, noted = fresh, shownAll = all, shownVaults = vaults
        guard !list.isEmpty else {
            if !all.isEmpty || !vaults.isEmpty || !held.isEmpty { publish(Built(vaults: [], held: [:], all: [], texts: [:], heads: [:], sites: [:])); loaded = true }
            else if !loaded { loaded = true }
            pruneFresh()
            return
        }
        // `loading` only before the first pass is done: a refresh with something to show must not blink the lists.
        let wasLoading = !loaded
        if wasLoading { loading = true }
        defer { if wasLoading { loading = false } }
        // Vaults pulled side by side, at most 3 at a time. A vault that does not answer keeps what is held (or stays out).
        let pulled: [String: Held] = await withTaskGroup(of: (String, Held?).self) { group -> [String: Held] in
            var next: [String: Held] = [:], i = 0, tasks = 0
            while i < list.count || tasks > 0 {
                while i < list.count, tasks < 3 {
                    let id = list[i].id; i += 1; tasks += 1
                    group.addTask(priority: .utility) {
                        (id, await VaultIndex.pull(id, session: s, cached: cached, shown: have[id], noted: noted[id]))
                    }
                }
                if let (id, h) = await group.next() {
                    tasks -= 1
                    if let h { next[id] = h } else if let old = have[id] { next[id] = old }
                }
            }
            return next
        }
        guard gen == generation, app.session === s, Self.canRefresh(stage: app.stage) else { return }
        // The same vaults at the same revisions: no build, no publish (nothing on screen changed).
        var same = list == shownVaults && pulled.count == have.count
        if same { for (id, h) in pulled where have[id]?.reached != h.reached { same = false; break } }
        if same {
            if !loaded { loaded = true }
            pruneFresh()
            return
        }
        let built: Built = await Task.detached(priority: .utility) { () -> Built in
            var b = VaultIndex.build(vaults: list, held: pulled)
            b.sameAll = b.all == shownAll; b.sameVaults = b.vaults == shownVaults
            return b
        }.value
        guard gen == generation, app.session === s, Self.canRefresh(stage: app.stage) else { return }
        publish(built)
        if !loaded { loaded = true }
        pruneFresh()
    }

    /// One vault for `refreshOnce`, off the main actor: a list `loadItems` just noted when it is not older than what is
    /// held, else only the rows since what is held. nil: no answer (the caller keeps what is held).
    nonisolated private static func pull(_ id: String, session s: PassSession, cached: Bool, shown: Held?, noted: Held?) async -> Held? {
        if let noted, noted.reached >= (shown?.reached ?? 0) { return noted }
        let base = shown.map { (revision: $0.revision, items: $0.items) }
        do {
            let p: ItemCache.Pulled
            if cached { p = try ItemCache.pull(session: s, vaultId: id, shown: base) }
            else if let base {
                // The offline vault keeps no cache file: pull since what is held and merge here.
                let json = try s.pullItems(vaultId: id, since: base.revision)
                let d = try ItemCache.rows(json)
                if d.rows.isEmpty { return shown }
                let items = ItemCache.merge(base.items, changed: Set(d.rows.map(\.id)), live: try Decode.items(json, vault: id))
                return Held(revision: d.revision, items: items, reached: max(shown?.reached ?? 0, d.rows.map(\.revision).max() ?? 0))
            } else { p = try ItemCache.full(session: s, vaultId: id, cache: false) }
            if cached { p.persist() }
            return Held(revision: p.revision, items: p.items, reached: max(p.reached, shown?.reached ?? 0))
        } catch { return nil }
    }

    /// Drops noted lists the index holds at the same or a later revision now.
    private func pruneFresh() {
        fresh = fresh.filter { (held[$0.key]?.reached ?? 0) < $0.value.reached }
    }

    /// A list `loadItems` just pulled: the next pass uses it for that vault instead of asking again.
    func note(_ vault: String, revision: UInt64, items: [VaultItem], reached: UInt64 = 0) {
        let new = Held(revision: revision, items: items, reached: reached)
        if let old = fresh[vault], old.reached > new.reached { return }
        fresh[vault] = new
    }

    /// The list the index holds for a vault (or one noted newer, not yet published), for `loadItems`.
    func heldList(_ vault: String) -> (revision: UInt64, items: [VaultItem])? {
        if let f = fresh[vault], f.reached >= (held[vault]?.reached ?? 0) { return (f.revision, f.items) }
        return held[vault].map { ($0.revision, $0.items) }
    }

    /// Drops every decrypted item and search text. Called by lock and sign-out.
    func forgetHeld() { held = [:]; fresh = [:]; revisions = [:]; own = [:] }

    /// A row this iPhone wrote (saved, or nil when trashed) at `revision`: put in its place by title in the held list,
    /// `all` and the search texts now, before the next pull. Remembered until a pull reaches `revision`.
    func take(vault: String, id: String, item: VaultItem?, revision: UInt64) {
        own[id] = (vault: vault, revision: revision, item: item)
        if let h = held[vault] { held[vault] = Held(revision: h.revision, items: Self.placed(item, id: id, in: h.items), reached: h.reached) }
        if let f = fresh[vault] { fresh[vault] = Held(revision: f.revision, items: Self.placed(item, id: id, in: f.items), reached: f.reached) }
        guard vaults.contains(where: { $0.id == vault }) else { return }
        all = Self.placed(item, id: id, in: all)
        if let item {
            texts[id] = Self.searchText(item.item)
            let (head, site) = Self.headAndSite(item.item)
            heads[id] = head; sites[id] = site
        } else {
            texts[id] = nil; heads[id] = nil; sites[id] = nil
        }
    }

    /// A pulled list with the rows this iPhone wrote that `revision` (the pull's) has not reached yet. Only `publish`
    /// forgets them: a pass over all vaults that began before the write may still come in.
    func withOwn(_ vault: String, _ revision: UInt64, _ items: [VaultItem]) -> [VaultItem] {
        var out = items
        for (id, o) in own where o.vault == vault && revision < o.revision { out = Self.placed(o.item, id: id, in: out) }
        return out
    }

    /// `list` with the row of `id` replaced by `row` (nil: taken out), put in its place by title (binary search).
    nonisolated static func placed(_ row: VaultItem?, id: String, in list: [VaultItem]) -> [VaultItem] {
        var out = list
        if let i = out.firstIndex(where: { $0.id == id }) { out.remove(at: i) }
        guard let row else { return out }
        var lo = 0, hi = out.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if out[mid].item.title.localizedCaseInsensitiveCompare(row.item.title) == .orderedAscending { lo = mid + 1 } else { hi = mid }
        }
        out.insert(row, at: lo)
        return out
    }

    /// Drops the vaults that are not in `ids` at once (travel mode hides a vault, or it was left), without a pull.
    /// A refresh that is running ends without publishing, because `generation` moved.
    func keepOnly(_ ids: Set<String>) {
        guard held.keys.contains(where: { !ids.contains($0) }) || vaults.contains(where: { !ids.contains($0.id) })
            || own.values.contains(where: { !ids.contains($0.vault) }) else { return }
        generation += 1
        let left = vaults.filter { ids.contains($0.id) }
        let kept = held.filter { ids.contains($0.key) }
        fresh = fresh.filter { ids.contains($0.key) }
        own = own.filter { ids.contains($0.value.vault) }
        publish(Self.build(vaults: left, held: kept))
        if self === VaultIndex.shared { SharedItems.shared.clear() }   // travel mode hides items shared one by one too: read again at the next search
        if running != nil { again = true }
    }
    func clear() {
        generation += 1
        runId += 1; running = nil; again = false   // a pass that still waits on the server does not hold up the next unlock
        all = []; vaults = []; held = [:]; fresh = [:]; texts = [:]; heads = [:]; sites = [:]; own = [:]
        revisions = [:]; loading = false; loaded = false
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
        var texts: [String: String] = [:], heads: [String: String] = [:], sites: [String: String] = [:]
        texts.reserveCapacity(sorted.count); heads.reserveCapacity(sorted.count); sites.reserveCapacity(sorted.count)
        for r in sorted {
            texts[r.id] = searchText(r.item)
            let (head, site) = headAndSite(r.item)
            heads[r.id] = head; sites[r.id] = site
        }
        return Built(vaults: vaults, held: held, all: sorted, texts: texts, heads: heads, sites: sites)
    }

    /// Puts a built index on screen. A row this iPhone wrote whose vault list is still at a lower revision is put back
    /// over it; once the vault is at the write's revision the row is forgotten and the pulled list stands.
    func publish(_ b: Built) {
        let listed = Set(b.vaults.map(\.id))
        var nextHeld = b.held, kept = own.filter { listed.contains($0.value.vault) }, touched = false
        for (id, o) in own where listed.contains(o.vault) {
            guard let h = nextHeld[o.vault] else { continue }
            if h.reached >= o.revision { kept[id] = nil; continue }
            nextHeld[o.vault] = Held(revision: h.revision, items: Self.placed(o.item, id: id, in: h.items), reached: h.reached)
            touched = true
        }
        own = kept
        held = nextHeld
        let reached = nextHeld.mapValues { $0.reached }
        if reached != revisions { revisions = reached }
        if !b.sameVaults { vaults = b.vaults }
        if !touched {
            texts = b.texts; heads = b.heads; sites = b.sites
            if !b.sameAll { all = b.all }
            return
        }
        let sorted = ItemCache.sorted(b.vaults.flatMap { nextHeld[$0.id]?.items ?? [] })
        var texts: [String: String] = [:], heads: [String: String] = [:], sites: [String: String] = [:]
        texts.reserveCapacity(sorted.count); heads.reserveCapacity(sorted.count); sites.reserveCapacity(sorted.count)
        for r in sorted {
            texts[r.id] = Self.searchText(r.item)
            let (head, site) = Self.headAndSite(r.item)
            heads[r.id] = head; sites[r.id] = site
        }
        self.texts = texts; self.heads = heads; self.sites = sites
        all = sorted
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
            let head = heads[r.id] ?? Self.headAndSite(r.item).head
            let site = sites[r.id] ?? Self.headAndSite(r.item).site
            if words.allSatisfy({ head.contains($0) }) { out.append(Hit(row: r, tier: 0, via: nil)) }
            else if words.allSatisfy({ site.contains($0) }) { out.append(Hit(row: r, tier: 1, via: nil)) }
            else { out.append(Hit(row: r, tier: 2, via: Self.via(r.item, site: site, words: words))) }
        }
        return out.enumerated().sorted { ($0.element.tier, $0.offset) < ($1.element.tier, $1.offset) }.map(\.element)
    }

    nonisolated static func hostPort(_ url: String) -> String? { SiteText.hostPort(url) }
    nonisolated static func splitSite(_ url: String) -> (String, String) { SiteText.split(url) }

    /// The folded texts of an item that rank it: tier 0 (title, user name, email, website hosts) and the same with
    /// website paths and queries (tier 0 and 1).
    nonisolated static func headAndSite(_ it: PassItem) -> (head: String, site: String) {
        let sites = it.urls.map(splitSite)
        let head = fold(([it.title, it.username ?? "", it.field("email") ?? ""] + sites.map(\.0)).joined(separator: "\n"))
        let site = fold(([head] + sites.map(\.1)).joined(separator: "\n"))
        return (head, site)
    }

    /// Tier 2: the name of the first source (notes, tags, a field that is no secret) that holds a word the website,
    /// title and user name do not.
    nonisolated static func via(_ it: PassItem, site: String, words: [String]) -> String? {
        let rest = words.filter { !site.contains($0) }
        let sources: [(String, String)] = [(String(localized: "Notes"), fold(it.notes)), (String(localized: "Tags"), fold(it.tags.joined(separator: " ")))]
            + it.allFields.filter { !$0.isSecret }.map { ($0.name, fold($0.value)) }
        return sources.first { s in rest.contains { s.1.contains($0) } }?.0
    }

    /// The tier of an item whose texts hold every word (see `Hit`).
    nonisolated static func rank(_ it: PassItem, words: [String]) -> (Int, String?) {
        let (head, site) = headAndSite(it)
        if words.allSatisfy({ head.contains($0) }) { return (0, nil) }
        if words.allSatisfy({ site.contains($0) }) { return (1, nil) }
        return (2, via(it, site: site, words: words))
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
        fold(([it.title, it.username ?? "", it.field("email") ?? "", it.notes] + it.urls + it.tags + it.allFields.filter { !$0.isSecret }.map(\.value)).joined(separator: "\n"))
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
