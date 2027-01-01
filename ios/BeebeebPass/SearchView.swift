import BeebeebWide
import SwiftUI
import os

/// A type filter of Search, offered as a suggested token of the search field (P1W-04b's Logins, Notes, Cards, Has 2FA).
enum SearchToken: String, Identifiable, CaseIterable, Hashable {
    case favorite, login, note, card, passkey, twoFactor
    var id: String { rawValue }
    var title: LocalizedStringKey {
        switch self { case .favorite: "Favorites"; case .login: "Logins"; case .note: "Notes"; case .card: "Cards"; case .passkey: "Passkeys"; case .twoFactor: "Has two-factor" }
    }
    var symbol: String {
        switch self { case .favorite: "star.fill"; case .login: "key"; case .note: "note.text"; case .card: "creditcard"; case .passkey: "person.badge.key"; case .twoFactor: "lock.badge.clock" }
    }
}

/// Search (P1W-04b on system components): the root of the search tab. `.searchable` with type tokens, the account menu and a
/// vault menu in the toolbar, an inset-grouped list (Recently added before typing, then the results). The matching is
/// `VaultIndex.search` over the texts prepared once per refresh, so a key costs one pass over folded strings.
struct SearchView: View {
    @Environment(\.appHandle) private var handle
    private var app: AppModel { handle.model! }
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var sharedItems = SharedItems.shared
    @StateObject private var shares = ShareModel()
    @ObservedObject private var access = PassAccessStore.shared
    @FocusState private var focused: Bool
    let router: PassRouter   // not observed: only called from actions
    @ObservedObject var memory: ListMemory
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    private var query: String { memory.query }
    private var tokens: [SearchToken] { memory.tokens }
    @State private var results: [VaultItem] = []
    /// Found items that other people shared one by one, under the person's own.
    @State private var sharedHits: [SharedItems.Entry] = []
    /// Item id -> the field a tier-2 result matched in (notes, a tag, a custom field).
    @State private var via: [String: String] = [:]
    @State private var pause: Task<Void, Never>?
    #if DEBUG
    @State private var lastMs = ""   // the proof reads the time of the last key from the accessibility tree
    #endif

    private static let log = Logger(subsystem: "io.beebeeb.pass.timing", category: "search")
    private var scopeVault: VaultInfo? {
        if case .vault(let id) = index.scope { return index.vaults.first { $0.id == id } }
        return nil
    }
    private var scopeName: String { scopeVault?.name ?? String(localized: "All vaults") }
    private var prompt: Text {
        if let v = scopeVault { return Text("Search \(v.name)") }
        return Text("Search all vaults")
    }
    private var types: Set<String> { Set(tokens.filter { $0 != .twoFactor && $0 != .favorite }.map(\.rawValue)) }
    private var hasCode: Bool { tokens.contains(.twoFactor) }
    private var typed: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty || !tokens.isEmpty }
    /// The tokens not in the field yet. In a wide window they stand in the page until something is typed.
    private var suggested: Binding<[SearchToken]> {
        .constant(width != .narrow && !typed ? [] : SearchToken.allCases.filter { !tokens.contains($0) })
    }

    var body: some View {
        let _ = Perf.body("Search", results.count)
        Group {
            if access.noCopy { NoCopyView().environmentObject(app) } else { list }
        }
    }

    private var list: some View {
        ScrollViewReader { proxy in
        List { content }
            .listStyle(.insetGrouped)
            .navigationTitle("Search")
            .navigationBarTitleDisplayMode(.large)
            .toolbar {
                AccountItem(showsVaultFilter: true)
                ToolbarItem(placement: .topBarTrailing) { vaultMenu }
            }
            .searchable(text: $memory.query, tokens: $memory.tokens, suggestedTokens: suggested, placement: .automatic, prompt: prompt) { token in
                Label(token.title, systemImage: token.symbol)
            }
            // The system search tab hides the navigation bar while the field is active (wave 4 sim leg: 0 bars, so no
            // avatar and no vault menu); keep the title and the toolbar items up during search.
            .searchPresentationToolbarBehavior(.avoidHidingContent)
            .searchFocused($focused)
            .onChange(of: memory.asks) { focused = true }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .overlay { if typed && results.isEmpty && sharedHits.isEmpty && index.loaded { none } }
            .scrollDismissesKeyboard(.interactively)
            .environmentObject(shares)
            // No manual focus: `.tabViewSearchActivation(.searchTabSelection)` (MainTabs) activates the field itself (about 200 ms
            // after the tab is selected); the old 150 ms `focused = true` only repeated that (pass-ios-launch 104).
            .onAppear {
                recompute(timed: false)
            }
            // 100 ms pause in typing before the filter runs (pass-ios-launch 90); an emptied field answers at once.
            .onChange(of: query) { _, q in
                pause?.cancel()
                if q.trimmingCharacters(in: .whitespaces).isEmpty { recompute(timed: true); return }
                pause = Task {
                    try? await Task.sleep(for: .milliseconds(100))
                    guard !Task.isCancelled else { return }
                    recompute(timed: true)
                }
            }
            .onChange(of: tokens) { _, _ in recompute(timed: false) }
            .onChange(of: index.scope) { _, _ in recompute(timed: false) }
            .onChange(of: index.all) { _, _ in recompute(timed: false) }
            .onChange(of: sharedItems.entries) { _, _ in recompute(timed: false) }
            // Also when a search begins: the tabs can be built behind the lock screen, where nothing is read. At most once a minute.
            // And when a vault goes or comes during one: the shared items were dropped then.
            .task(id: typed ? index.vaults.count : -1) { await sharedItems.refresh(app: app) }
            #if DEBUG
            .overlay(alignment: .bottomTrailing) {
                Text(verbatim: lastMs).font(.caption2).opacity(0.02).frame(width: 40, height: 10).accessibilityIdentifier("search-ms")
            }
            #endif
            .modifier(ListSteps {
                typed ? results.map(page) + sharedHits.map { OpenPage.shared($0.share, $0.row, shares) } : index.recentlyAdded(limit: 5).map(page)
            } scroll: { p in proxy.scrollTo(p.id.split(separator: ":").last.map(String.init) ?? "") })
        }
    }

    private func page(_ row: VaultItem) -> OpenPage {
        .item(row, shares) { Signpost.begin("item-open"); RecentUse.shared.touch(row.id) }
    }

    /// The filters before anything is typed: a card beside the page, two beside each other over the full width.
    @ViewBuilder private var filters: some View {
        if width == .side {
            Section { ForEach(SearchToken.allCases) { filter($0).foregroundStyle(.primary).hoverEffect(.highlight) } }
        } else if width == .upright {
            Section {
                LazyVGrid(columns: [GridItem(.flexible(), spacing: Space.md), GridItem(.flexible())], spacing: Space.md) {
                    ForEach(SearchToken.allCases) { token in
                        filter(token).buttonStyle(.plain).contentShape(.hoverEffect, RoundedRectangle(cornerRadius: 22)).hoverEffect(.highlight)
                    }
                }
                .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
            }
        }
    }

    private func filter(_ token: SearchToken) -> some View {
        Button { memory.tokens = [token] } label: {
            HStack(spacing: 14) {
                Image(systemName: token.symbol).foregroundStyle(t.textSecondary).font(width == .side ? .footnote.weight(.semibold) : .body)
                    .frame(width: 30, height: 30).background(width == .side ? t.tile : .clear, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
                Text(token.title).fontWeight(width == .upright ? .medium : .regular)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, width == .upright ? 18 : 0).frame(minHeight: width == .upright ? 64 : nil)
            .background(width == .upright ? t.card : .clear, in: RoundedRectangle(cornerRadius: 22))
            .contentShape(Rectangle())
        }
        .accessibilityIdentifier("search-filter-\(token.rawValue)")
    }

    private func recompute(timed: Bool) {
        let start = DispatchTime.now().uptimeNanoseconds
        if timed { Signpost.begin("search-key") }
        defer { if timed { Signpost.end("search-key") } }
        let hits = typed ? index.hits(query, types: types, hasCode: hasCode).filter { !tokens.contains(.favorite) || $0.row.item.favorite } : []
        results = hits.map(\.row)
        sharedHits = typed && !tokens.contains(.favorite) ? sharedItems.hits(query, types: types, hasCode: hasCode, scope: index.listedScope) : []
        via = Dictionary(hits.compactMap { h in h.via.map { (h.row.id, $0) } }, uniquingKeysWith: { a, _ in a })
        if timed {
            let ms = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
            #if DEBUG
            lastMs = String(format: "%.2f", ms)
            #endif
            Self.log.notice("t07 key len=\(query.count, privacy: .public) results=\(results.count, privacy: .public) ms=\(ms, format: .fixed(precision: 2), privacy: .public)")
        }
    }

    /// The vault filter: a toolbar menu with an inline picker on the scope (shared with Home and the account menu).
    private var vaultMenu: some View {
        Menu {
            Picker("Search in", selection: Binding(get: { index.listedScope }, set: { index.scope = $0 })) {
                Text("All vaults").tag(VaultScope.all).accessibilityIdentifier("search-scope-all")
                ForEach(index.vaults) { v in Text(verbatim: v.name).tag(VaultScope.vault(v.id)).accessibilityIdentifier("search-scope-\(v.name)") }
            }
            .pickerStyle(.inline)
        } label: {
            Label { Text(verbatim: scopeName) } icon: {
                Image(systemName: scopeVault == nil ? "square.stack.3d.up" : "square.stack.3d.up.fill")
            }
        }
        .accessibilityIdentifier("search-chip-vault")
        .accessibilityLabel(Text("Vault"))
        .accessibilityValue(Text(verbatim: scopeName))
    }

    // MARK: content

    @ViewBuilder private var content: some View {
        if !typed {
            filters
            let recent = index.recentlyAdded(limit: 5)
            if !recent.isEmpty {
                Section("Recently added") { ForEach(recent) { resultRow($0) } }
            }
        } else {
            if !results.isEmpty {
                // No header: a section header under the system search field showed through the field text (TF 2409, 12-17).
                Section {
                    ForEach(results) { resultRow($0) }
                } footer: {
                    countFooter
                }
            }
            if !sharedHits.isEmpty {
                Section {
                    ForEach(sharedHits) { SharedHitRow(entry: $0) }
                } header: {
                    Text("Shared with me")
                } footer: {
                    if results.isEmpty { countFooter }
                }
                .environmentObject(shares)
            }
        }
    }

    private var countFooter: some View {
        Text("^[\(results.count + sharedHits.count) result](inflect: true) · Search runs on this \(BBDevice.word), over titles, usernames, websites, tags and notes.")
            .accessibilityIdentifier("search-count")
    }

    /// Interfaces "Rows": monogram, title, "<host, username or type> · <vault>", the system chevron; copy and favorite in
    /// the swipe actions and the context menu.
    private func resultRow(_ row: VaultItem) -> some View {
        // The user name or email, always; the host only when there is none (VaultItem.subtitle). A match in another field says which.
        let sub = [row.subtitle, via[row.id].map { String(localized: "in \($0)") } ?? index.vault(of: row)?.name].compactMap { $0 }.joined(separator: " · ")
        let password = row.item.password.flatMap { $0.isEmpty ? nil : $0 }
        let username = row.item.username.flatMap { $0.isEmpty ? nil : $0 }
        return PassLink(page(row)) {
            HStack(spacing: 12) {
                ItemMonogram(row: row)
                RowWords { Text(verbatim: row.item.title).font(.body) } second: {
                    Text(verbatim: sub).font(.subheadline).foregroundStyle(.secondary)
                        .fitLines().truncationMode(.middle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                PasskeyBadge(row.item.hasPasskey)
                if row.item.favorite {
                    Image(systemName: "star.fill").font(.footnote).foregroundStyle(.yellow).accessibilityLabel(Text("Favorite"))
                }
            }
        }
        .accessibilityIdentifier("search-row-\(row.item.title)")
        .swipeActions(edge: .trailing) {
            if let password { Button("Copy password", systemImage: "key") { copy(password) }.tint(.blue) }
            else if let username { Button("Copy username", systemImage: "person") { copy(username) }.tint(.blue) }
        }
        .swipeActions(edge: .leading) {
            if app.mayWrite, row.canFavorite(app.vaults) { favoriteButton(row).tint(.yellow) }
        }
        .contextMenu {
            if let username { Button("Copy username", systemImage: "person") { copy(username) } }
            if let password { Button("Copy password", systemImage: "key") { copy(password) } }
            if app.mayWrite, row.canFavorite(app.vaults) { favoriteButton(row) }
        }
    }

    private func favoriteButton(_ row: VaultItem) -> some View {
        Button(row.item.favorite ? "Remove from favorites" : "Add to favorites", systemImage: row.item.favorite ? "star.slash" : "star") {
            Task { await app.tell(await app.setFavorite(row, on: !row.item.favorite)) }
        }
    }

    /// 60 s, this device only, as the vault list's copy.
    private func copy(_ s: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: s]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
    }

    /// PI-03d (before-PI-03d.png): the system's no-result view and copy ("No Results for ..." / "Check the spelling ...").
    private var none: some View {
        ContentUnavailableView.search(text: query.trimmingCharacters(in: .whitespaces))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("search-none")
    }
}
