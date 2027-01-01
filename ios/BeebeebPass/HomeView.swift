import BeebeebWide
import SwiftUI

/// Which items were used lately, for Home's "Recently used": the uses core keeps (`lastUsed` per vault, written by AutoFill
/// and synced with the vault) and the items opened or copied in this app since the unlock (memory only, gone on lock).
@MainActor
final class RecentUse: ObservableObject {
    static let shared = RecentUse()
    /// Item id -> last use in milliseconds.
    @Published private(set) var used: [String: Int64] = [:]
    private var loadedFor: Set<String> = []

    func touch(_ id: String, at: Date = .now) {
        used[id] = max(used[id] ?? 0, Int64(at.timeIntervalSince1970 * 1000))
    }

    /// The newest core use per item of every listed vault, once per vault per unlock.
    func load(app: AppModel, vaults: [String]) async {
        guard !app.localUnlocked else { return }
        let ids = vaults.filter { !loadedFor.contains($0) }
        guard !ids.isEmpty else { return }
        loadedFor.formUnion(ids)
        let s = app.session
        let found = await Task.detached { () -> [String: Int64] in
            var out: [String: Int64] = [:]
            for id in ids {
                for (item, keys) in (try? s.lastUsed(vaultId: id)) ?? [:] {
                    if let ms = keys.values.max() { out[item] = max(out[item] ?? 0, ms) }
                }
            }
            return out
        }.value
        for (k, v) in found { used[k] = max(used[k] ?? 0, v) }
    }

    /// Lock and sign-out (AppModel) call this. It publishes only when something was held: a write of an empty value still
    /// fires objectWillChange, and Home observes this object (pass-ios-items-autofill 23).
    func clear() {
        if !used.isEmpty { used = [:] }
        loadedFor = []
    }

    /// Live sync: the next `load` reads this vault's uses again.
    func forget(_ vault: String) { loadedFor.remove(vault) }

    /// When an item was last used, created or changed, whichever is newest (web's `recentAt`).
    static func recentAt(_ row: VaultItem, used: [String: Int64]) -> Int64 { max(used[row.id] ?? 0, row.item.created, row.item.updated) }

    /// Newest first by `recentAt`, so a login just made is there before it was ever opened (141); an item with no time is left out.
    static func recent(_ items: [VaultItem], used: [String: Int64], limit: Int) -> [VaultItem] {
        Array(items.map { (row: $0, at: recentAt($0, used: used)) }.filter { $0.at > 0 }.sorted { $0.at > $1.at }.prefix(limit).map(\.row))
    }
}

/// Home (Guus on TestFlight 2064): "Recently used" at the top, then every item of the scope, searchable in place with the
/// system pull-down field. Favorites carry a star in the list; there is no Favorites or Health section here.
struct HomeView: View {
    @Environment(\.appHandle) private var handle
    private var app: AppModel { handle.model! }
    /// Mirrors of the three AppModel fields Home reads, so Home re-runs for these only, not for every AppModel publish.
    @ObservedObject private var access = PassAccessStore.shared
    @State private var appItems: [VaultItem] = []
    @State private var appBusy = false
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var health = HealthStore.shared
    @ObservedObject private var recentUse = RecentUse.shared
    @ObservedObject private var sharedItems = SharedItems.shared
    @StateObject private var shares = ShareModel()
    @Environment(\.theme) private var t
    /// The ids of `app.vaults`, kept like `appItems`: Home does not observe the AppModel.
    @State private var appVaultIds: [String] = []
    let router: PassRouter   // not observed: only called from actions
    @ObservedObject var memory: ListMemory
    @State private var importing = false
    @State private var healthStarted = false
    /// The question about the backup of before Turn on sync; asked once per unlock, as the tabs are built anew for each.
    @State private var askOldBackup = false
    @State private var askedOldBackup = false
    @State private var reported = 0
    private var query: String { memory.query }
    /// The query the list filters by: `query` after a 100 ms pause in typing (pass-ios-launch 90: every key rebuilt up to 1243 rows, so a fast
    /// typist ran one rebuild per key). Cleared at once when the field empties, so the full list is back without a wait.
    private var applied: String { memory.applied }
    @State private var pause: Task<Void, Never>?

    /// The one vault Home shows, when the account menu picked one; nil for All vaults.
    private var scopeVault: VaultInfo? {
        if case .vault(let id) = index.scope { return index.vaults.first { $0.id == id } }
        return nil
    }
    private var scopeName: String? { scopeVault?.name }
    private var caption: String { scopeName ?? String(localized: "All vaults") }
    /// Without any vault it stays true while a check runs: the travel mode sheet hangs on the view that shows then.
    private var empty: Bool {
        index.loaded && index.all.isEmpty && appItems.isEmpty && ((index.vaults.isEmpty && app.vaults.isEmpty) || (!index.loading && !appBusy))
    }
    /// Nothing to show yet and the index has not finished its first read: a skeleton, never the empty state.
    private var skeleton: Bool { !index.loaded && index.all.isEmpty && appItems.isEmpty }
    /// Every item of the scope. Guus on 2093: the list read "All items · 0" while the vault list held 973. The index fills in the
    /// background (it can lag behind the selected vault's own list, or hold a scope that matches nothing), so Home falls back to
    /// the whole index, then to the selected vault's list, rather than showing nothing.
    private var homeItems: [VaultItem] {
        let s = index.inScope
        // A vault picked in the filter shows its items even when it has none (an empty vault read as "everything" before).
        if !s.isEmpty || (scopeName != nil && !index.all.isEmpty) { return s }
        if !index.all.isEmpty { return index.all }
        return appItems
    }
    private var homeHits: [VaultItem] {
        if !index.all.isEmpty { return index.search(applied, types: [], hasCode: false) }
        let hits = index.all.isEmpty ? appItems : index.all
        let q = VaultIndex.fold(applied.trimmingCharacters(in: .whitespaces))
        return hits.filter { VaultIndex.searchText($0.item).localizedCaseInsensitiveContains(q) }
    }
    private var searching: Bool { !applied.trimmingCharacters(in: .whitespaces).isEmpty }

    private var noItems: some View {
        // A system empty state (Guus on 2069) with one main button; importing is plain words under it (PI-03c).
        VStack(spacing: Space.md) {
            if app.planLine { PlanLine().padding(.horizontal, Space.lg) }
            ContentUnavailableView {
                Label("No items yet", systemImage: "key")
            } description: {
                if app.mayWrite {
                    Text(app.localUnlocked ? "Add your first item, or import your passwords from another password manager. Everything is encrypted on this \(BBDevice.word)."
                                           : "Add your first item, or import your passwords from another password manager. Everything is encrypted on this \(BBDevice.word) before it syncs.")
                }
            } actions: {
                if app.mayWrite {
                    Button { addItem() } label: { Label("Add item", systemImage: "plus") }
                        .buttonStyle(.main(wide: false))
                        .accessibilityIdentifier("home-empty-add")
                    Button { importing = true } label: {
                        Label("Import passwords", systemImage: "square.and.arrow.down").font(.headline).foregroundStyle(t.textSecondary)
                            .padding(.horizontal, 14).frame(minHeight: 44).contentShape(Rectangle())
                    }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("home-empty-import")
                }
            }
            .accessibilityIdentifier("home-empty")
        }
    }

    var body: some View {
        let _ = Perf.loopCheck("HomeView")
        Group {
            if access.noCopy { NoCopyView() }
            else if empty {
                if index.vaults.isEmpty { NoVaultsView(app: app) { noItems } } else { noItems }
            } else if skeleton {
                SkeletonList()
            } else {
                list.safeAreaInset(edge: .top, spacing: 0) { filterChip }
            }
        }
        .navigationTitle("Home")
        // One vault picked in the account menu: its name under the title, the system's own subtitle. All vaults needs none.
        .navigationSubtitle(empty ? "" : scopeName ?? "")
        .navigationDestination(isPresented: $importing) { ImportView(entry: .settings) }
        .toolbar {
            AccountItem(showsVaultFilter: true)
            ToolbarItem(placement: .primaryAction) {
                if app.mayWrite {
                    Button { addItem() } label: { Label("Add item", systemImage: "plus") }
                        .accessibilityIdentifier("add-item-home")
                }
            }
        }
        .task { await oldBackupQuestion() }
        .deleteCopiesAsk(isPresented: $askOldBackup) { delete in
            let backup = BackupEngine.shared
            backup.oldBackupAnswered()
            guard delete else { return }
            Task {
                await backup.vaultGone(deleteCopies: true)
                if backup.hasCopies { backup.deleteFailed = true }   // the app root says so, in the words of Turn on sync
            }
        }
        .task(id: index.vaults.map(\.id)) {
            guard VaultIndex.canRefresh(stage: app.stage) else { return }
            await recentUse.load(app: app, vaults: index.vaults.map(\.id))
        }
        // AutoFill may have saved or used a login while Pass was in the background (141): read what changed since, uses too.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in
            Task { await refreshOnReturn() }
        }
        .onAppear { appItems = app.items; appBusy = app.busy; appVaultIds = app.vaults.map(\.id) }
        .onReceive(app.$vaults) { appVaultIds = $0.map(\.id) }
        .onReceive(app.$items) { appItems = $0 }
        .onReceive(app.$busy.removeDuplicates()) { appBusy = $0 }
        // No `.onReceive(app.$stage)` here (pass-ios-items-autofill 23): SwiftUI resubscribes onReceive on every body run and a
        // @Published publisher replays its current value, so while the tabs are built under the lock (stage .locked) a
        // `recentUse.clear()` there re-ran this body, which resubscribed, which cleared again: the main thread at 100 % and the
        // unlock spinner forever. AppModel clears RecentUse on lock and sign-out.
        .task {
            // The index is empty although the vault list is not: ask for it again (one pass; a running one folds this in).
            if index.all.isEmpty, !appItems.isEmpty, VaultIndex.canRefresh(stage: app.stage) { await index.refresh(app: app) }
        }
        .task {
            // The Health tab's report starts here once per unlock when none is held; not on every appearance.
            guard !healthStarted, health.summary == nil, VaultIndex.canRefresh(stage: app.stage) else { return }
            healthStarted = true
            reported = index.all.count
            await healthReport()
        }
        // The report was made over fewer items (the first pull ends after Home appears, or an item was added): once more.
        .onChange(of: index.all.count) { _, n in
            guard healthStarted, n != reported else { return }
            reported = n
            Task { await healthReport() }
        }
    }

    /// Health asks for the same report with the same numbers, so it is made once.
    private func healthReport() async {
        await health.refreshIfNeeded(app: app, count: index.all.count, newest: index.all.lazy.map(\.item.updated).max() ?? 0)
    }

    /// Pass locked before the last page of Turn on sync had its answer. The tabs can be built behind the lock screen, and
    /// another sheet can be open: the question waits for both.
    private func oldBackupQuestion() async {
        guard !askedOldBackup, await BackupEngine.shared.oldBackupWaits() else { return }
        while app.stage != .unlocked || BackupEngine.covered() {
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
        }
        guard !Task.isCancelled, !askedOldBackup, BackupEngine.shared.oldBackupNoted else { return }
        askedOldBackup = true
        askOldBackup = true
    }

    private func refreshOnReturn() async {
        guard VaultIndex.canRefresh(stage: app.stage) else { return }
        await app.freshen()
        let ids = index.vaults.map(\.id)
        ids.forEach(recentUse.forget)
        await recentUse.load(app: app, vaults: ids)
    }

    /// One vault picked: its name and a one-tap way back to every vault.
    @ViewBuilder private var filterChip: some View {
        if let name = scopeName {
            Button { index.scope = .all } label: {
                HStack(spacing: 8) {
                    Image(systemName: "line.3.horizontal.decrease.circle.fill").accessibilityHidden(true)
                    Text("Only \(name)").lineLimit(1)
                    Spacer(minLength: 8)
                    Text("Show all").foregroundStyle(.secondary)
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary).accessibilityHidden(true)
                }
                .font(.subheadline.weight(.medium)).padding(.horizontal, Space.md).padding(.vertical, 8)
                .background(.thinMaterial, in: Capsule()).padding(.horizontal, Space.md).padding(.vertical, 4)
            }
            .buttonStyle(.plain).hoverEffect(.highlight).accessibilityIdentifier("home-filter-chip")
            .accessibilityLabel(Text("Showing only \(name). Show all vaults"))
        }
    }

    private var list: some View {
        let items = homeItems
        Perf.body("Home", items.count)
        let hits = searching ? homeHits : []
        let recent = searching ? [] : RecentUse.recent(items, used: recentUse.used, limit: 5)
        let sharedHits = searching ? sharedItems.hits(applied, types: [], hasCode: false, scope: index.listedScope) : []
        let loading = index.loading
        // False while a vault is still being read (travel mode just went off): the head then shows no count.
        let listed = Set(index.vaults.map(\.id))
        let complete = appVaultIds.allSatisfy(listed.contains)
        // The rows are a separate Equatable view that does not observe the AppModel: Home's body re-ran 8 to 20 times around an
        // unlock or an item open (every AppModel publish), and each run diffed all 1000 rows (measured, pass-ios-items-autofill 07).
        return HomeList(items: items, recent: recent, hits: hits, sharedHits: sharedHits, complete: complete, query: applied, searching: searching, loading: loading, app: app, router: router, shares: shares, mayWrite: app.mayWrite, planLine: app.planLine)
            .equatable()
            .searchable(text: $memory.query, prompt: Text("Search \(caption)"))
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .overlay {
                if searching && hits.isEmpty && sharedHits.isEmpty && !loading {
                    ContentUnavailableView.search(text: applied.trimmingCharacters(in: .whitespaces))
                }
            }
            .onChange(of: query) { _, q in
                pause?.cancel()
                if q.trimmingCharacters(in: .whitespaces).isEmpty { memory.applied = q; return }
                Signpost.begin("search-key")
                pause = Task {
                    try? await Task.sleep(for: .milliseconds(100))
                    guard !Task.isCancelled else { return }
                    memory.applied = q
                }
            }
            .scrollDismissesKeyboard(.interactively)
            // Also when a search begins: the tabs can be built behind the lock screen, where nothing is read. At most once a minute.
            // And when a vault goes or comes during one: the shared items were dropped then.
            .task(id: searching ? index.vaults.count : -1) { await sharedItems.refresh(app: app) }
            .accessibilityIdentifier("home")
    }

    /// With one vault in scope the new item goes there, and that vault becomes the selected one; else it goes into one of their own.
    private func addItem() {
        if case .vault(let id) = index.scope, app.selected?.id != id, let v = index.vaults.first(where: { $0.id == id }) {
            app.selected = v
            Task { await app.loadItems() }
        }
        router.sheet = .newItem(vault: scopeVault?.id, ground: false)
    }

    /// The password of a login, else the username; nil when the item has neither.
    static func copyValue(_ row: VaultItem) -> (value: String, password: Bool)? {
        if row.item.type == "login", let p = row.item.password, !p.isEmpty { return (p, true) }
        if let u = row.item.username, !u.isEmpty { return (u, false) }
        return nil
    }

    /// 60 s, this device only, as the vault list's copy.
    static func copyText(_ s: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: s]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
    }

    /// "Today", "Yesterday" or a short date. `created` is in milliseconds.
    static func when(_ created: Int64, now: Date = Date(), calendar: Calendar = .current) -> String {
        let d = Date(timeIntervalSince1970: Double(created) / 1000)
        if calendar.isDate(d, inSameDayAs: now) { return String(localized: "Today") }
        if calendar.isDate(d, inSameDayAs: calendar.date(byAdding: .day, value: -1, to: now) ?? now) { return String(localized: "Yesterday") }
        return d.formatted(.dateTime.day().month(.abbreviated))
    }
}

/// Home's list: inputs by value, so it re-renders only when they change.
private struct HomeList: View, Equatable {
    let items: [VaultItem]
    let recent: [VaultItem]
    let hits: [VaultItem]
    let sharedHits: [SharedItems.Entry]
    let complete: Bool
    let query: String
    let searching: Bool
    let loading: Bool
    let app: AppModel          // not observed: only called from actions
    let router: PassRouter     // nor this
    let shares: ShareModel
    let mayWrite: Bool
    let planLine: Bool

    static func == (a: HomeList, b: HomeList) -> Bool {
        a.query == b.query && a.searching == b.searching && a.loading == b.loading && a.items == b.items && a.recent == b.recent && a.hits == b.hits
            && a.sharedHits == b.sharedHits && a.complete == b.complete && a.mayWrite == b.mayWrite && a.planLine == b.planLine
    }

    var body: some View {
        let _ = Perf.body("HomeList", items.count)
        let _ = searching ? Signpost.end("search-key") : ()
        ScrollViewReader { proxy in
        List {
            if searching {
                if items.isEmpty && loading { loadingRow }
                if !hits.isEmpty {
                    Section {
                        ForEach(hits) { itemRow($0) }
                    } header: {
                        Text("^[\(hits.count) result](inflect: true)").accessibilityIdentifier("home-search-count")
                    }
                }
                if !sharedHits.isEmpty {
                    Section("Shared with me") { ForEach(sharedHits) { SharedHitRow(entry: $0) } }.environmentObject(shares)
                }
            } else {
                if planLine {
                    Section { PlanLine().environmentObject(app).listRowInsets(EdgeInsets()).listRowBackground(Color.clear) }
                }
                AutoFillCard(logins: items.filter { $0.item.type == "login" }.count, planLine: planLine)
                if !recent.isEmpty {
                    Section("Recently used") { ForEach(recent) { itemRow($0, recent: true) } }
                }
                Section {
                    if items.isEmpty && loading { loadingRow }
                    ForEach(items) { row in itemRow(row).onAppear { Signpost.end("unlocked-to-list"); Signpost.end("unlock-to-list"); Signpost.end("cold-start-to-list") } }
                } header: {
                    (complete ? Text("All items · \(items.count)") : Text("All items")).accessibilityIdentifier("home-all-header")
                }
            }
        }
        .listStyle(.insetGrouped)
        .modifier(ListSteps {
            searching ? hits.map(page) + sharedHits.map { OpenPage.shared($0.share, $0.row, shares) } : items.map(page)
        } scroll: { p in
            // A row that is under "Recently used" too has the same name twice.
            if !recent.contains(where: { "item:\($0.id)" == p.id }) { proxy.scrollTo(p.id.split(separator: ":").last.map(String.init) ?? "") }
        })
        }
    }

    private func page(_ row: VaultItem) -> OpenPage {
        .item(row, shares) { Signpost.begin("item-open"); RecentUse.shared.touch(row.id) }
    }

    private var loadingRow: some View {
        HStack(spacing: 12) { ProgressView(); Text("Loading your items").foregroundStyle(.secondary) }.frame(maxWidth: .infinity)
    }

    // MARK: rows

    private func itemRow(_ row: VaultItem, recent: Bool = false) -> some View {
        let secret = HomeView.copyValue(row)
        return PassLink(page(row)) {
            HStack(spacing: Space.md) {
                ItemMonogram(row: row)
                RowWords { Text(verbatim: row.item.title) } second: {
                    Text(verbatim: row.subtitle).font(.subheadline).foregroundStyle(.secondary)
                        .fitLines().truncationMode(.middle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                PasskeyBadge(row.item.hasPasskey)
                if row.item.favorite {
                    Image(systemName: "star.fill").font(.footnote).foregroundStyle(.yellow)
                        .accessibilityLabel(Text("Favorite"))
                }
            }
        }
        .accessibilityIdentifier(recent ? "home-recent-\(row.item.title)" : "home-row-\(row.item.title)")
        .swipeActions(edge: .leading) {
            if let secret {
                Button(secret.password ? "Copy password" : "Copy username", systemImage: "doc.on.doc") { copy(row, secret.value) }
                    .tint(.blue)
            }
        }
        .swipeActions(edge: .trailing) {
            if mayWrite, row.canFavorite(app.vaults) { favoriteButton(row).tint(.yellow) }
        }
        .contextMenu {
            if let u = row.item.username, !u.isEmpty { Button("Copy username", systemImage: "person") { copy(row, u) } }
            if let p = row.item.password, !p.isEmpty { Button("Copy password", systemImage: "key") { copy(row, p) } }
            if mayWrite, row.canFavorite(app.vaults) { favoriteButton(row) }
            if mayWrite, row.item.type != "account", VaultIndex.shared.vaults.filter(\.canWrite).count > 1 {
                Button("Move to vault...", systemImage: "folder") { router.sheet = .move(row) }.accessibilityIdentifier("move-row")
            }
        }
    }

    private func favoriteButton(_ row: VaultItem) -> some View {
        Button(row.item.favorite ? "Remove from favorites" : "Add to favorites", systemImage: row.item.favorite ? "star.slash" : "star") {
            Task { await app.tell(await app.setFavorite(row, on: !row.item.favorite)) }
        }
    }

    private func copy(_ row: VaultItem, _ s: String) {
        HomeView.copyText(s)
        RecentUse.shared.touch(row.id)
    }

}
