import BeebeebWide
import Combine
import SwiftUI

/// PI-03: vault list on system chrome (large title, toolbar, searchable, inset-grouped list). The tab bar is MainTabs.
struct VaultListView: View {
    @EnvironmentObject var app: AppModel
    /// What the list shows (Interfaces): the selected vault, or every vault (optionally one type). Read from 09 on.
    let scope: ListScope
    /// The vault this page was opened for; `app.selected` changes by itself when that vault goes.
    let opened: VaultInfo?
    @ObservedObject private var memory: ListMemory
    init(scope: ListScope, opened: VaultInfo? = nil, memory: ListMemory) { self.scope = scope; self.opened = opened; self.memory = memory }
    @EnvironmentObject private var router: PassRouter
    @Environment(\.bbWidth) private var width
    /// The vault picked since, in the Vaults and types sheet; nil until then: `opened`.
    private var current: String? { router.picked }
    /// The vault of this list. Beside or over it an item of another vault can be open, and then that one is the selected vault.
    private var vault: VaultInfo? {
        guard width != .narrow, let id = current ?? opened?.id else { return app.selected }
        return app.vaults.first { $0.id == id } ?? app.selected
    }
    private var isSelected: Bool { vault?.id == app.selected?.id }
    /// Its sheets read the selected vault.
    private func selectShown() {
        guard let vault, !isSelected else { return }
        app.selected = vault
        Task { await app.loadItems() }
    }
    @Environment(\.theme) private var t
    @Environment(\.selectTab) private var selectTab
    private var query: String { memory.query }
    private var chip: String { memory.chip }
    @ObservedObject private var undo = UndoToast.shared
    @ObservedObject private var backup = BackupEngine.shared
    @StateObject private var shares = ShareModel()
    @Environment(\.scenePhase) private var phase
    @State private var wasBackgrounded = false   // reload on .active only after a real .background; the live socket covers inactive flips
    /// The rows in view: turning changes the height of every row, and the list goes back to the first of them.
    @State private var inView = RowsInView()
    /// Where the "<vault> · n items" line sits in the window, and whether this list is the page on screen.
    /// A reference box, not @State: the subtitle's window frame changes on every scroll frame (the large title collapses), and a
    /// state write re-rendered the whole list at 60 Hz (measured: VaultList body 360x in 8 s of scrolling, pass-ios-items-autofill 07).
    @State private var subtitleFrame = FrameBox()
    @State private var onScreen = false
    /// The list's width. The bar centres the line's item, so the item is as wide as the page minus the large title's
    /// 16 pt margins and the line sits at its leading edge, under the title.
    @State private var pageWidth: CGFloat = 0
    /// Interfaces 6f: "" all types, "passkey" items with a passkey, else an item `type`. Written by VaultsSheet's TYPES
    /// section and by the chips; search ignores it and keeps its own scope chip.
    @AppStorage("vault-type-filter") private var storedTypeFilter = ""
    @ObservedObject private var index = VaultIndex.shared
    @State private var opening = false
    /// Items of the vaults that need a newer version of Pass, shown at the foot of All items.
    @State private var unread = 0
    /// All items itself, not a list of one type or the favorites.
    private var everyItem: Bool { if case .allVaults(let type) = scope { return (type ?? "").isEmpty } else { return false } }
    private var allScope: Bool { if case .allVaults = scope { return true } else { return false } }
    /// The type an all-vaults list is limited to; the selected vault's list reads the shared filter instead.
    private var typeFilter: String { allScope ? "" : storedTypeFilter }
    /// The items the list works on; an all-vaults list of one type holds only that type, so search stays inside it.
    private var source: [VaultItem] {
        if gone { return [] }
        guard case .allVaults(let t) = scope else { return ownItems }
        switch t ?? "" {
        case "": return index.all
        case "passkey": return index.all.filter { $0.item.hasPasskey }
        case "favorite": return index.all.filter { $0.item.favorite }
        case let k: return index.all.filter { $0.item.type == k }
        }
    }
    private var ownItems: [VaultItem] {
        // Just after a change of vault `items` still holds the one before.
        if isSelected, width == .narrow || (app.items.first.map { $0.vaultId == vault?.id } ?? true) { return app.items }
        return index.all.filter { $0.vaultId == vault?.id }
    }
    private var scopeTitle: Text {
        guard case .allVaults(let t) = scope else {
            if gone {
                guard let opened, !opened.name.isEmpty, current == nil || current == opened.id else { return Text("Vault") }
                return Text(verbatim: opened.name)
            }
            // One vault's list (from the Vaults tab): its name, not the word "Vault" (rc3).
            if let name = vault?.name, !name.isEmpty { return Text(verbatim: name) }
            return Text("Vault")
        }
        return Text(Self.typeTitle(t))
    }
    private static func typeTitle(_ t: String?) -> LocalizedStringKey {
        switch t {
        case nil, "": return "All items"
        case "login": return "Logins"
        case "note": return "Notes"
        case "card": return "Cards"
        case "server": return "Servers"
        case "ssh": return "SSH keys"
        case "api_credential": return "API credentials"
        case "passkey": return "Passkeys"
        case "favorite": return "Favorites"
        default: return "All items"
        }
    }
    private func vaultName(_ r: VaultItem) -> String? { allScope ? index.vault(of: r)?.name : nil }
    /// Search result, letter groups, typed list and reused count, worked out once per change of items, query, type or chip.
    @State private var cache = VaultListCache()
    private var view: VaultListCache.Snapshot { cache.snapshot(items: source, query: query, chip: chip, typeFilter: typeFilter) }
    /// PI-03b: after unlock the pull is running and nothing has arrived yet.
    private var loading: Bool { allScope ? index.loading && index.all.isEmpty : isSelected ? app.busy && app.items.isEmpty : index.loading && ownItems.isEmpty }
    private static let chips = ["All", "Logins", "Notes", "Servers", "Cards", "Passkeys"]
    private static let chipKeys = ["All": "", "Logins": "login", "Notes": "note", "Servers": "server", "Cards": "card", "Passkeys": "passkey"]
    private func ofType(_ i: VaultItem) -> Bool {
        switch typeFilter {
        case "": return true
        case "passkey": return i.item.hasPasskey
        default: return i.item.type == typeFilter
        }
    }
    private var subtitle: String {
        if gone { return "" }
        if allScope { return String(AttributedString(localized: "^[\(view.typed.count) item](inflect: true)", comment: "Line under the title of an all-vaults list: how many items it shows").characters) }
        let place = app.localUnlocked ? BackupCopy.placeNow(backup) : vault?.name ?? String(localized: "Personal", comment: "Name of the default vault")
        if loading { return place }
        // AttributedString applies the plural agreement; String(localized:) alone leaves the markup in.
        let count = String(AttributedString(localized: "^[\(view.typed.count) item](inflect: true)").characters)
        if vault?.role == "viewer" { return "\(place) · \(count) · \(InviteMap.roleWord("viewer"))" }
        return "\(place) · \(count)"
    }
    private func chipOn(_ c: String) -> Bool { searching ? chip == c : Self.chipKeys[c] == typeFilter }
    /// DEBUG stage for PI-22r: SIMCTL_CHILD_BB_DEBUG_LEFT_VAULT=1 shows the left-vault state without a real leave.
    private var debugLeft: Bool {
        #if DEBUG
        return ProcessInfo.processInfo.environment["BB_DEBUG_LEFT_VAULT"] == "1"
        #else
        return false
        #endif
    }

    /// PI-21m: the header share button shows for a vault the user owns (not one shared with me), also when it is empty.
    /// DEBUG: SIMCTL_CHILD_BB_DEBUG_SHARED_HEADER=1 treats the selected vault as shared with me.
    private var canShareVault: Bool {
        guard let v = vault, shares.sharedLoaded else { return false }
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_DEBUG_SHARED_HEADER"] == "1" { return false }
        #endif
        return !shares.sharedVaults.contains { $0.vaultId == v.id }
    }

    /// Somebody has this vault, is invited to it, or still has items of it. Taking that back works on an ended plan too.
    private var hasPeople: Bool {
        guard let v = vault else { return false }
        return !shares.vaultInvites.isEmpty || !shares.leftBehind.isEmpty || shares.membersVault == v.id && shares.members.count > 1
    }

    /// Only after leaving it here. A shared vault that went by itself was left elsewhere or taken back: `gone` has the words for both.
    private var showLeft: Bool { shares.leftVault != nil || debugLeft }
    /// The vault this page is for is not in the list any more: hidden by travel mode, deleted, or no longer shared.
    nonisolated static func isGone(shown: String?, vaults: [String], unlocked: Bool) -> Bool {
        guard unlocked, let shown else { return false }
        return !vaults.contains(shown)
    }
    private var gone: Bool {
        !allScope && !showLeft && Self.isGone(shown: current ?? opened?.id, vaults: app.vaults.map(\.id), unlocked: app.stage == .unlocked)
    }
    /// The vault is in the list again: the page shows it, not the vault that was selected meanwhile.
    private func showAgain() {
        guard let id = current ?? opened?.id, let v = app.vaults.first(where: { $0.id == id }), app.selected?.id != id else { return }
        app.pickedVaultId = id
        app.selected = v
        Task { await app.loadItems() }
    }
    private var plainTop: Bool { typeFilter.isEmpty && query.isEmpty }
    private var searching: Bool { !query.isEmpty }
    /// PI-03d / PI-03i: while searching the scope chips read "All vaults", "Logins", "Notes", "Servers".
    private var chipList: [String] { searching ? Array(Self.chips.dropLast(2)) : Self.chips }
    private func chipTitle(_ c: String) -> LocalizedStringKey {
        switch c {
        case "All": return searching ? "All vaults" : "All"
        case "Logins": return "Logins"
        case "Notes": return "Notes"
        case "Servers": return "Servers"
        case "Passkeys": return "Passkeys"
        default: return "Cards"
        }
    }

    var body: some View {
        let v = Perf.time("VaultList.view") { view }
        Perf.body("VaultList", source.count)
        return ScrollViewReader { proxy in list(v)
            .modifier(ListSteps { (searching ? v.filtered : v.pinned + v.groups.flatMap(\.1)).map { OpenPage.item($0, shares) } } scroll: { proxy.scrollTo($0.id.dropFirst("item:".count).description) })
            .onChange(of: width == .upright) {
                guard let id = inView.first(of: searching ? v.filtered : v.pinned + v.groups.flatMap(\.1)) else { return }
                Task { proxy.scrollTo(id, anchor: .top) }
            }
        }
    }

    private func list(_ v: VaultListCache.Snapshot) -> some View {
        List {
            if !allScope && !gone {
            Section {
                ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.sm) {
                        ForEach(chipList, id: \.self) { c in
                            Button { if searching { memory.chip = c } else { storedTypeFilter = Self.chipKeys[c] ?? "" } } label: {
                                Text(chipTitle(c)).font(.footnote.weight(.semibold)).lineLimit(1).fixedSize()
                                    .foregroundStyle(chipOn(c) ? t.surface : t.textSecondary)
                                    .padding(.horizontal, Space.md).padding(.vertical, 6)
                                    .background(chipOn(c) ? t.text : t.tile, in: Capsule())
                            }
                            .buttonStyle(.plain)
                                .contentShape(.hoverEffect, Capsule()).hoverEffect(.highlight)
                                .accessibilityAddTraits(chipOn(c) ? .isSelected : [])
                                .accessibilityIdentifier("chip-\(c)")
                                .id(c)
                        }
                    }
                    .padding(.horizontal, Space.lg)   // inside the scroll, so the last chip scrolls fully into view
                }
                // A selected chip off the right edge (Passkeys, last) scrolls whole into view, not cut to "Pa".
                .onAppear { if let c = chipList.first(where: chipOn) { proxy.scrollTo(c, anchor: .trailing) } }
                .onChange(of: typeFilter) { _, _ in if let c = chipList.first(where: chipOn) { withAnimation { proxy.scrollTo(c, anchor: .trailing) } } }
                }
                .padding(.bottom, Space.sm)   // PI-03: 8 pt between the chips and the Health card
                .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
            }
            .listSectionSeparator(.hidden).listRowSeparator(.hidden).listSectionSpacing(Space.xs)
            }
            if plainTop && !loading && !allScope && !gone {   // PI-03b: chips, then the placeholder card only
                Section {
                    Button { selectTab(.health) } label: {
                        HStack(spacing: Space.md) {
                            IconTile(systemName: "heart", tint: t.green, fill: t.green.opacity(0.16))
                            RowWords(atEnd: true) { Text("Health").font(.body.weight(.medium)) } second: {
                                Group {
                                    if v.reusedCount > 0 { Text("\(v.reusedCount) reused", comment: "Health row: number of passwords used by more than one login") }
                                    else { Text("No reused passwords") }
                                }.font(.subheadline).foregroundStyle(t.textSecondary)
                            }
                            if width != .upright { Spacer() }
                            if width != .side { Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary).accessibilityHidden(true) }
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).hoverEffect(.highlight).accessibilityElement(children: .combine).accessibilityIdentifier("health-row")
                }
                .listSectionSpacing(width == .upright ? 12 : 0)   // the next section's letter header draws the gap
            }
            if !query.isEmpty && v.groups.isEmpty && !gone {
                Section {
                    VStack(spacing: Space.md) {
                        Image(systemName: "magnifyingglass").font(.title2).foregroundStyle(t.textSecondary)
                            .frame(width: 52, height: 52).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .accessibilityHidden(true)
                        Text("No match for \u{201C}\(query)\u{201D}").font(.title3.weight(.semibold)).multilineTextAlignment(.center)
                        Text("Search looks at titles, usernames, websites and field names. It runs on this \(BBDevice.word), so nothing you type is sent.")
                            .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, Space.xxl)
                    .accessibilityElement(children: .contain).accessibilityIdentifier("search-no-match")
                    .listRowBackground(Color.clear)
                }
            }
            if showLeft && !allScope {
                Section { LeftVaultView(from: shares.leftVault?.fromEmail ?? "").frame(minHeight: 360).listRowBackground(Color.clear) }
            } else if gone {
                Section { GoneVaultView(app: app).frame(minHeight: 360).listRowBackground(Color.clear) }
            } else if loading {
                Section { LoadingRows() }
            } else if source.isEmpty && !(allScope || !isSelected ? index.loading : app.busy) {
                Section {
                    ContentUnavailableView("No items yet", systemImage: "key",
                                           description: Text(verbatim: allScope ? String(localized: "Nothing of this kind in your vaults.") : (app.mayWrite && (allScope || (vault?.canWrite ?? true)) ? String(localized: "Add an item to this vault with the + button.") : "")))
                        .listRowBackground(Color.clear).accessibilityIdentifier("vault-empty")
                }
            }
            if searching && !v.filtered.isEmpty {
                Section {
                    resultRows(v.filtered)
                } header: {
                    Text("^[\(v.filtered.count) result](inflect: true)", comment: "Header over the search results").textCase(.uppercase).accessibilityIdentifier("search-results-header")
                } footer: {
                    Text("Search runs on this \(BBDevice.word), over titles, usernames and websites. Nothing you type is sent.")
                        .accessibilityIdentifier("search-footer")
                }
            }
            if !searching && width == .upright {
                // One card over the full width: a letter stands in the margin, once, before its first item.
                if !v.pinned.isEmpty || !v.groups.isEmpty {
                    Section {
                        resultRows(v.pinned, margin: "")
                        ForEach(v.groups, id: \.0) { letter, rows in resultRows(rows, margin: letter) }
                    }
                }
            }
            if !searching && width != .upright && !v.pinned.isEmpty {
                Section { resultRows(v.pinned) }.listSectionSpacing(0)
            }
            ForEach(searching || width == .upright ? [] : v.groups, id: \.0) { letter, rows in
                // PI-03: 16 pt from the card above to the letter, 10 pt from the letter to its card (the header draws both).
                Section {
                    resultRows(rows)
                } header: {
                    Text(letter).font(.footnote).foregroundStyle(t.textSecondary)
                        .listRowInsets(EdgeInsets(top: 12, leading: 16, bottom: 6, trailing: 16))
                }
                .sectionIndexLabel(letter)
                .listSectionSpacing(0)
            }
            if everyItem && !searching && !loading && unread > 0 {
                Section {
                    Text(verbatim: Self.unreadWords(unread))
                        .font(.subheadline).foregroundStyle(t.textTertiary).multilineTextAlignment(.center)
                        .frame(maxWidth: .infinity)
                        .listRowBackground(Color.clear)
                        .accessibilityIdentifier("unread-footer")
                }
            }
        }
        .listStyle(.insetGrouped)
        .tint(t.textSecondary)   // PI-03: the A-Z index is grey; the bar's buttons sit outside the list and keep the app tint
        .environment(\.defaultMinListRowHeight, 1).environment(\.defaultMinListHeaderHeight, 1)   // the chips row is as tall as its chips plus its own 8 pt
        .background(WindowTap(box: subtitleFrame, active: onScreen && !searching && !allScope) { selectShown(); router.sheet = .vaults })
        .onAppear { onScreen = true }.onDisappear { onScreen = false }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pageWidth = $0 }
        .listSectionIndexVisibility(searching || width == .upright ? .hidden : .visible)
        .accessibilityIdentifier("vault-list")
        .navigationTitle(scopeTitle)
        .searchable(text: $memory.query, placement: .navigationBarDrawer(displayMode: .always), prompt: loading || gone ? Text("Search", comment: "Placeholder of the vault search field while the vault loads") : Text("Search ^[\(source.count) item](inflect: true)", comment: "Placeholder of the vault search field"))
        .toolbar {
            // PI-03 / PI-O03 / PI-03h: the "<vault> · n items" line with the frame's chevron sits between the title and
            // the search field and opens Vaults and types. The bar's large-title area delivers no taps to SwiftUI, so
            // WindowTap opens the sheet for a tap inside this line's frame.
            ToolbarItem(placement: .largeSubtitle) {
                if allScope {
                    Text(subtitle).font(.body).foregroundStyle(t.text).accessibilityIdentifier("vault-subtitle")
                        .frame(width: pageWidth > 32 ? pageWidth - 32 : nil, alignment: .leading)
                } else {
                Button { selectShown(); router.sheet = .vaults } label: {
                    Label(subtitle, systemImage: "chevron.down").labelStyle(TrailingIconLabel())
                        .font(.body).foregroundStyle(t.text).contentShape(Rectangle())
                        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { subtitleFrame.frame = $0 }
                }
                .buttonStyle(.plain).accessibilityLabel(gone ? Text("Vaults and types") : Text(verbatim: subtitle)).accessibilityHint("Opens vaults and types").accessibilityIdentifier("vault-subtitle")
                .onDisappear { subtitleFrame.frame = .zero }
                .frame(width: pageWidth > 32 ? pageWidth - 32 : nil, alignment: .leading)
                }
            }
            ToolbarItemGroup(placement: .primaryAction) {
                if canShareVault && !allScope && !gone && (app.mayWrite || hasPeople) {
                    Button { if let row = vault.flatMap(anchor) { selectShown(); router.sheet = .share(row, whole: true, shares) } } label: { Label("Share vault", systemImage: "point.3.connected.trianglepath.dotted") }
                        .accessibilityIdentifier("share-vault")
                }
                if app.mayWrite && !gone && (allScope || (vault?.canWrite ?? true)) {
                    Button { router.sheet = .newItem(vault: into, ground: true) } label: { Label("New item", systemImage: "plus") }
                        .accessibilityIdentifier("add-item")
                }
            }
        }
        .refreshable { if app.syncStopped { await app.askPlan() } else { await app.loadVaults(); await shares.refresh(app: app, vault: allScope ? nil : vault?.id); await loadUnread() } }
        .onChange(of: app.pickedVaultId) { _, id in if !allScope { router.picked = id } }
        .onChange(of: router.picked) { _, id in if id == nil, !allScope, width != .narrow, let opened { app.pickedVaultId = opened.id } }
        .onChange(of: gone) { was, now in if was && !now { showAgain() } }
        .onChange(of: phase) { _, p in
            if p == .background { wasBackgrounded = true }
            if p == .active, wasBackgrounded { wasBackgrounded = false; if app.stage == .unlocked { Task { await app.freshen(); await shares.refresh(app: app, vault: allScope ? nil : vault?.id); await loadUnread() } } }
        }
        // Waits for `stage == .unlocked`: MainTabs may be built behind the lock screen while the unlock runs (App.swift), and
        // a share refresh before AppModel.loadPeers() has put the peer pins back would pin wrongly. The id carries the stage, so the task starts when it turns.
        .task(id: ReadyKey(unlocked: app.stage == .unlocked, vault: allScope && width != .narrow ? nil : vault?.id)) {
            guard app.stage == .unlocked else { return }
            if app.selected != nil { shares.leftVault = nil }
            await shares.refresh(app: app, vault: allScope ? nil : vault?.id)
            if !app.mayWrite, canShareVault, let v = vault?.id { await shares.refreshOwner(app: app, vault: v) }
        }
        .task(id: index.vaults.map { "\($0.id) \(index.revisions[$0.id] ?? 0)" }) { await loadUnread() }
        .navigationDestination(item: $router.over) { _ in SharedWithMeView().environmentObject(shares).modifier(ListPage(tab: .vaults)) }
        .environmentObject(shares)
    }

    /// The server leaves out what this version can't read and says how many there were per vault; summed here.
    static func unreadWords(_ n: Int) -> String {
        n == 1
            ? "1 item needs a newer version of Pass. It is safe and stays where it is."
            : "\(n) items need a newer version of Pass. They are safe and stay where they are."
    }

    private func loadUnread() async {
        guard everyItem, app.stage == .unlocked, !index.vaults.isEmpty else { unread = 0; return }
        let s = app.session, local = app.localUnlocked, ids = index.vaults.map(\.id)
        let total = await Task.detached(priority: .userInitiated) { () -> Int? in
            var sum = 0
            for id in ids {
                // Live: asks without holding the session, so a lock, an unlock or a save never waits for it.
                let json = local ? try? s.pullItems(vaultId: id, since: 0)
                    : try? s.pullItemsLive(vaultId: id, since: ItemCache.revision(vaultId: id) ?? 0)
                guard let json else { return nil }
                sum += Decode.unread(json)
            }
            return sum
        }.value
        guard everyItem, app.session === s else { return }
        if let total { unread = total }   // no answer: the number stands
    }

    /// Where "+" puts the new item: the vault that was opened or picked here; nil: one of their own.
    private var into: String? {
        if allScope { return nil }
        if width == .narrow { return app.selected?.id != app.pickedVaultId ? nil : app.pickedVaultId }
        return vault?.id
    }

    /// `margin`: the letter that stands before the first of these rows; nil: the list has no margin for letters.
    @ViewBuilder private func resultRows(_ rows: [VaultItem], margin: String? = nil) -> some View {
                    ForEach(rows) { row in
                        PassLink(OpenPage.item(row, shares)) {
                            HStack(spacing: 0) {
                                if let margin {
                                    Text(verbatim: row.id == rows.first?.id ? margin : "").font(.subheadline.weight(.semibold)).foregroundStyle(t.textSecondary)
                                        .frame(minWidth: 28, alignment: .leading)
                                }
                                ItemRow(row: row, avatars: width == .narrow || shares.membersVault == row.vaultId ? shares.avatars(for: row.id, me: app.email) : [], vaultName: vaultName(row))
                            }
                        }
                        .accessibilityIdentifier("row-\(row.item.title)")
                        .onAppear { LaunchTiming.mark("first_row"); inView.add(row.id) }
                        .onDisappear { inView.remove(row.id) }
                        .swipeActions(edge: .trailing, allowsFullSwipe: canDelete(row)) {
                            // The Beebeeb Pass entry is protected: no delete.
                            // It still gets an action, so a swipe is never read as a tap that opens it; not in a vault somebody
                            // else owns, where only the owner changes it.
                            // No destructive role: iOS takes such a row away before the question is answered.
                            if canDelete(row) { Button("Delete", systemImage: "trash") { router.sheet = .delete(row) }.tint(.red) }
                            else if row.item.type == "account", app.mayWrite, row.canFavorite(app.vaults) {
                                Button(row.item.favorite ? "Unfavorite" : "Favorite", systemImage: row.item.favorite ? "star.slash" : "star") {
                                    Task { await app.tell(await app.setFavorite(row, on: !row.item.favorite)) }
                                }.tint(t.accent)
                            }
                        }
                        .contextMenu {
                            if let u = row.item.username, !u.isEmpty { Button("Copy username", systemImage: "person") { copy(u) } }
                            if let p = row.item.password, !p.isEmpty { Button("Copy password", systemImage: "key") { copy(p) } }
                            if app.mayWrite {
                                if row.canFavorite(app.vaults) {
                                    Button(row.item.favorite ? "Remove from favorites" : "Add to favorites", systemImage: row.item.favorite ? "star.slash" : "star") {
                                        Task { await app.tell(await app.setFavorite(row, on: !row.item.favorite)) }
                                    }.accessibilityIdentifier("favorite-row-toggle")
                                }
                                if row.item.type != "account", index.vaults.first(where: { $0.id == row.vaultId })?.canShareItems ?? true { Button("Share", systemImage: "square.and.arrow.up") { router.sheet = .share(row, whole: false, shares) } }
                                if row.item.type != "account", index.vaults.first(where: { $0.id == row.vaultId })?.canWrite ?? true, index.vaults.filter(\.canWrite).count > 1 { Button("Move to vault...", systemImage: "folder") { router.sheet = .move(row) } }
                                if canDelete(row) { Button("Delete", systemImage: "trash", role: .destructive) { router.sheet = .delete(row) } }
                            }
                        }
                    }
    }

    /// An item of the vault for its Sharing page, or a stand-in when it has none.
    private func anchor(_ v: VaultInfo) -> VaultItem? {
        ownItems.first { $0.vaultId == v.id && $0.item.type != "account" } ?? VaultItem.anchor(vault: v.id)
    }

    /// Not the Beebeeb Pass entry, and not in a shared vault this person can only read.
    private func canDelete(_ row: VaultItem) -> Bool {
        row.item.type != "account" && index.vaults.first { $0.id == row.vaultId }?.canWrite ?? true
    }

    private func copy(_ s: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: s]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
    }
}

/// Which rows of a list are in view. Not observed. When the whole list goes out of view it keeps the last of them.
@MainActor final class RowsInView {
    private var ids: Set<String> = []
    func add(_ id: String) { ids.insert(id) }
    func remove(_ id: String) { if ids.count > 1 { ids.remove(id) } }
    func first(of rows: [VaultItem]) -> String? { rows.first { ids.contains($0.id) }?.id }
}

final class FrameBox { var frame = CGRect.zero }

/// Calls `action` for a tap inside `box.frame` (window coordinates) while `active` and nothing is presented over the page.
/// The recogniser sits on the window and cancels no touches, so every other control keeps its taps.
private struct WindowTap: UIViewRepresentable {
    var box: FrameBox
    var active: Bool
    var action: () -> Void
    func makeUIView(context: Context) -> Probe { Probe() }
    func updateUIView(_ v: Probe, context: Context) { v.box = box; v.active = active; v.action = action }
    static func dismantleUIView(_ v: Probe, coordinator: ()) { v.detach() }

    final class Probe: UIView, UIGestureRecognizerDelegate {
        var box = FrameBox()
        var active = false
        var action: () -> Void = {}
        private lazy var tap: UITapGestureRecognizer = {
            let g = UITapGestureRecognizer(target: self, action: #selector(fired(_:)))
            g.cancelsTouchesInView = false; g.delegate = self
            return g
        }()
        override func didMoveToWindow() {
            super.didMoveToWindow()
            detach()
            window?.addGestureRecognizer(tap)
        }
        func detach() { tap.view?.removeGestureRecognizer(tap) }
        @objc private func fired(_ g: UITapGestureRecognizer) {
            guard active, let w = window, w.rootViewController?.presentedViewController == nil,
                  box.frame.insetBy(dx: -Space.sm, dy: -Space.sm).contains(g.location(in: w)), g.location(in: w).y > buttonsEnd(in: w) else { return }
            action()
        }
        /// Where the row with the buttons of the bar ends. With the large title gone the line lies unseen behind that row: Back is no tap on it.
        private func buttonsEnd(in w: UIWindow) -> CGFloat {
            var next: UIResponder? = self
            while let responder = next, !(responder is UIViewController) { next = responder.next }
            guard let bar = (next as? UIViewController)?.navigationController?.navigationBar else { return 0 }
            return bar.convert(CGPoint(x: 0, y: 60), to: w).y
        }
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
    }
}

private struct TrailingIconLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 4) { configuration.title; configuration.icon.font(.caption.weight(.semibold)).accessibilityHidden(true) }
    }
}

/// The 34 pt letter or symbol tile of a row, scaled with the text size.
struct IconTile: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 34
    var text: String? = nil
    var systemName: String? = nil
    /// Symbol colour and tile fill; nil = the grey tile with a secondary-label symbol.
    var tint: Color? = nil
    var fill: Color? = nil
    @Environment(\.bbWidth) private var width
    private var size: CGFloat { width == .upright ? side * 40 / 34 : side }
    var body: some View {
        Group {
            if let text { Text(text).font(.subheadline.weight(.semibold)) }
            else if let systemName { Image(systemName: systemName).foregroundStyle(tint ?? t.accentDeep) }
        }
        .frame(width: size, height: size).background(fill ?? t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
        .accessibilityHidden(true)
    }
}

struct ItemRow: View {
    @Environment(\.theme) private var t
    @Environment(\.bbWidth) private var width
    let row: VaultItem
    var avatars: [String] = []
    /// The row's vault name, shown at the end of the second line in an all-vaults list.
    var vaultName: String? = nil
    /// PI-03i: a card shows its last 4 digits, a passkey its site.
    private var subtitle: String {
        let base = baseSubtitle
        guard let vaultName, !vaultName.isEmpty else { return base }
        return "\(base) · \(vaultName)"
    }
    private var baseSubtitle: String {
        if row.item.type == "card", let n = cardNumber(row.item) { return "•••• \(n.suffix(4))" }
        if row.item.username == nil, let p = row.item.passkeys.first { return p.rpId }
        return row.subtitle
    }
    /// The dots of a card's masked number are not read; the last digits are, one by one.
    private var spokenSubtitle: String {
        if row.item.type == "card", let n = cardNumber(row.item) {
            return String(localized: "Card ending in \(n.suffix(4).map(String.init).joined(separator: " "))", comment: "VoiceOver: a card row, with the last 4 digits")
        }
        return subtitle
    }
    var body: some View {
        HStack(spacing: Space.md) {
            if row.item.type == "card" { IconTile(systemName: "creditcard", tint: t.textSecondary) } else { IconTile(text: String(row.item.title.prefix(1)).uppercased()) }
            RowWords {
                Text(row.item.title).font(.body.weight(.medium)).fitLines()
            } second: {
                Text(subtitle).font(row.item.type == "card" || row.item.username == nil && !row.item.passkeys.isEmpty ? .subheadline.monospaced() : .subheadline)
                    .foregroundStyle(t.textSecondary).fitLines()
                    .accessibilityLabel(spokenSubtitle)
            }
            if width != .upright { Spacer(minLength: 0) }
            PasskeyBadge(row.item.hasPasskey)
            SharedAvatars(emails: avatars)
        }
    }
}


/// The digits of a card's number field (the editor names it "Number"), or nil.
func cardNumber(_ item: PassItem) -> String? {
    let d = (item.field("Number") ?? item.field("Card number") ?? "").filter(\.isNumber)
    return d.count >= 4 ? d : nil
}

/// Opens an item from an all-vaults list: makes the row's vault the selected one first (ItemView, the editor and
/// sharing read it), then shows the item.
struct FocusedItemView: View {
    @EnvironmentObject var app: AppModel
    let row: VaultItem
    @State private var ready = false
    /// The item its edit was saved as, when `row` itself turned out to be deleted on another device.
    @State private var savedAs: VaultItem?
    init(row: VaultItem) { self.row = row }   // "item-open" begins at the tap (Home, Search rows), not here: a NavigationLink builds this view when its row renders
    var body: some View {
        Group {
            if ready { ItemView(row: savedAs ?? row, onSavedAsNew: { savedAs = $0 }, page: "item:\(row.id)").id((savedAs ?? row).id) } else { ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity) }
        }
        // The item shows at once from `row`; making its vault the selected one and reloading that vault never blocks it (measured: 250 ms of
        // spinner on 1000 items offline, a network pull more when synced).
        .task { Perf.mark("item.open"); app.focusNow(vaultOf: row); ready = true; Perf.mark("item.ready"); await Task.yield(); Signpost.end("item-open") }
    }
}

extension AppModel {
    /// Favorite on or off: the stored item with only `favorite` changed and `updated` touched (web's asFavorite),
    /// through the editor's raw-JSON path so tags, sections, passkeys and attachments stay. The save puts the row
    /// in the index and the list at once; the open vault stays the one that is open.
    @discardableResult func setFavorite(_ row: VaultItem, on: Bool) async -> Bool {
        guard var d = await draft(for: row) else { return sayGone() }
        let was = d.raw
        d.raw["favorite"] = on
        return await save(d, base: was)
    }

    /// Moves an item to another vault (core `move_item`: written into the target first, then deleted from the source, so a
    /// failure in between keeps it in both). Items with attachments stay put: their files live under the source path.
    /// Returns nil on success, else a message for the user.
    func moveItem(_ row: VaultItem, to target: VaultInfo) async -> String? {
        guard let d = await draft(for: row) else { return error ?? String(localized: "Could not read the item.") }
        if let a = d.raw["attachments"] as? [Any], !a.isEmpty {
            return AppModel.moveHasFilesCopy
        }
        let s = session, from = row.vaultId, id = row.id
        let ok = await runDetached({ try s.moveItem(fromVaultId: from, toVaultId: target.id, itemId: id) }) != nil
        let message = ok ? nil : (error ?? String(localized: "Could not move the item."))
        await loadItems()
        await VaultIndex.shared.refresh(app: self)
        if ok { return nil }
        if message == AppModel.moveHasFilesCopy { return message }   // refused by the core, nothing written
        return String(localized: "\(message ?? "") The item is still in its vault; check \(target.name) for a copy.", comment: "Move to vault failed; the reason and the target vault name")
    }
}

extension VaultInfo {
    /// Owner, manager and editor write; a viewer does not. A vault with no role (the offline vault) writes.
    var canWrite: Bool { (role.map { ["owner", "manager", "editor"].contains($0) } ?? true) && (role == nil || PassAccessStore.allowsWrites) }
    /// Owner and manager share an item; a viewer does not. A vault with no role (the offline vault) shares.
    var canShareItems: Bool { role.map { ["owner", "manager"].contains($0) } ?? true }
    /// This account's own vault. A vault with no role (the offline vault) is its own.
    var isOwn: Bool { role.map { $0 == "owner" } ?? true }
}

extension VaultItem {
    /// The Beebeeb Pass entry in a vault that somebody else owns: only the owner changes it.
    /// A favorite is a change of the item: not in a vault this person may only look at, and not on another person's entry.
    func canFavorite(_ vaults: [VaultInfo]) -> Bool {
        !isOthersEntry(vaults) && vaults.first { $0.id == vaultId }?.canWrite ?? true
    }
    func isOthersEntry(_ vaults: [VaultInfo]) -> Bool {
        item.type == "account" && vaults.first { $0.id == vaultId }?.isOwn == false
    }
    /// The newest copy of `row`: from `primary` (the selected vault's list), else `secondary` (the all-vaults index), else `row` itself.
    static func latest(of row: VaultItem, in primary: [VaultItem], then secondary: [VaultItem]) -> VaultItem {
        primary.first { $0.id == row.id && $0.vaultId == row.vaultId }
            ?? secondary.first { $0.id == row.id && $0.vaultId == row.vaultId } ?? row
    }
}

/// "Move to vault...": the writable vaults other than the item's own, then a confirmation.
struct MoveToVaultSheet: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let row: VaultItem
    var onMoved: () -> Void = {}
    @State private var target: VaultInfo?
    @State private var working = false
    @State private var failure: String?

    private var targets: [VaultInfo] {
        let list = index.vaults.isEmpty ? app.vaults : index.vaults
        return list.filter { $0.id != row.vaultId && $0.canWrite }
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(targets) { v in
                        Button { target = v } label: {
                            HStack(spacing: 12) {
                                Image(systemName: VaultIcon.of(v).symbol).foregroundStyle(VaultColor.of(v).fg(t)).accessibilityHidden(true)
                                Text(verbatim: v.name).foregroundStyle(t.text)
                                Spacer()
                            }
                        }.accessibilityIdentifier("move-target-\(v.name)")
                    }
                } header: { Text("Move \(row.item.title) to") }
                footer: {
                    if targets.isEmpty { Text("There is no other vault you can add items to.") }
                    else { Text("Fields, tags, passkeys and favorite stay with the item. It is removed from its current vault.") }
                }
                if let failure { Section { Text(verbatim: failure).foregroundStyle(t.redText).accessibilityIdentifier("move-error") } }
            }
            .navigationTitle("Move to vault")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("move-cancel") } }
            .disabled(working)
            .confirmationDialog(target.map { String(localized: "Move to \($0.name)?") } ?? "", isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } }), titleVisibility: .visible) {
                if let v = target {
                    Button("Move") { run(v) }.accessibilityIdentifier("move-confirm")
                }
                Button("Cancel", role: .cancel) { target = nil }
            }
        }
        .paywallAboveSheet(unsaved: false)
        .presentationDetents([.medium, .large])
    }

    private func run(_ v: VaultInfo) {
        working = true; failure = nil
        Task {
            let m = await app.moveItem(row, to: v)
            working = false
            if let m { failure = m } else { onMoved(); dismiss() }
        }
    }
}

/// Only the one-time code ticks: its own clock redraws this row each second, never the whole item page.
private final class CodeClock: ObservableObject {
    @Published var now = Date()
    let tick = Timer.publish(every: 1, on: .main, in: .common).autoconnect()
}

private struct CodeRow<Row: View>: View {
    @StateObject private var clock = CodeClock()
    let state: () -> TotpState?
    @ViewBuilder let row: (TotpState) -> Row

    var body: some View {
        let _ = clock.now
        Group { if let st = state() { row(st) } }
            .onReceive(clock.tick) { clock.now = $0 }
    }
}

/// PI-04 / PI-04b: a login, masked and revealed.
struct ItemView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.bbWidth) private var width
    let row: VaultItem
    /// Set when somebody shared this item by itself: it is in no vault of this person, so the page only shows it and copies from it.
    var sharedBy: SharedItemRow? = nil
    /// Shows the item an edit was saved as (`row` is deleted or in Trash by then); nil: back to the list.
    var onSavedAsNew: ((VaultItem) -> Void)? = nil
    /// The name the page was opened with (`PassLink`), when that is not the item's own.
    var page: String? = nil
    @Environment(\.bbWindow) private var window
    @Environment(\.scenePhase) private var scenePhase
    @State private var onScreen = false
    /// One thing over the full width: large on top, everything in the middle.
    private var up: Bool { width == .upright }
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss
    @Environment(\.closePage) private var closePage
    @State private var savedAsNew: String?
    @State private var vaultGone = false
    @State private var goneWhileEditing = false
    @State private var reveal = false
    @State private var revealed: Set<String> = []
    @State private var editing: Draft?
    @State private var warming = false
    @State private var confirmDelete = false
    @State private var sharing = false
    @State private var moving = false
    @State var deletingPasskey: PassPasskey?
    @EnvironmentObject var shares: ShareModel
    @ObservedObject private var index = VaultIndex.shared
    @State private var copiedId: String?
    @State var lastUsedAt: Date?
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .title) private var tile: CGFloat = 52
    @ScaledMetric(relativeTo: .caption) private var ring: CGFloat = 30

    /// The current copy (a save reloads the list), falling back to the row we were opened with.
    /// The open vault's list first, then the all-vaults index (an item opened from Home, Search or Health may sit in a vault
    /// that is not the selected one), so every reload shows the new fields and websites without reopening the item.
    /// A shared item is in neither list: the row is the copy that was opened.
    var item: PassItem { sharedBy != nil ? row.item : VaultItem.latest(of: row, in: app.items, then: index.all).item }
    /// The vault this item is in, from the list or the all-vaults index.
    private var home: VaultInfo? { index.vaults.first { $0.id == row.vaultId } ?? app.vaults.first { $0.id == row.vaultId } }
    /// May this person change or move the item: not on an ended plan, not an item shared with them alone, only in a vault they write to.
    private var mayEdit: Bool { app.mayWrite && sharedBy == nil && (home?.canWrite ?? true) && !row.isOthersEntry(app.vaults) }
    /// Note, card and passkey items show their type icon in the header tile, like the design; logins show the letter.
    private var headerSymbol: String? {
        if item.hasPasskey { return "person.badge.key" }
        switch item.type {
        case "note": return "doc.text"
        case "card": return "creditcard"
        default: return nil
        }
    }

    /// The positions of the login's user and password fields by the shared rule (CredentialFields: any stored name,
    /// `Username`, `Email`, `Password` too). A card's or identity's fields are its own rows, never credentials.
    private var credentialIndices: (user: Int?, password: Int?) {
        guard item.type != "card" && item.type != "identity" else { return (nil, nil) }
        let names = item.fields.map(\.name), kinds = item.fields.map(\.kind)
        return (CredentialFields.userIndex(names: names, kinds: kinds),
                CredentialFields.passwordIndex(names: names, kinds: kinds, type: item.type))
    }
    private var credentialUser: String? { credentialIndices.user.map { item.fields[$0].value }.flatMap { $0.isEmpty ? nil : $0 } }
    private var credentialPassword: String? { credentialIndices.password.map { item.fields[$0].value }.flatMap { $0.isEmpty ? nil : $0 } }

    /// Every other field: exactly the two credential fields are left out (they have their own rows with the eye).
    private var shownFields: [ItemField] {
        let c = credentialIndices
        let skip = Set([c.user, c.password].compactMap { $0 })
        return item.fields.enumerated().filter { !skip.contains($0.offset) && !$0.element.value.isEmpty }.map(\.element)
    }

    /// Item type "account" (the Beebeeb account entry) has its own screen.
    var body: some View {
        Group {
            if vaultGone { Color.clear }
            else if item.type == "account", sharedBy == nil { AccountEntryView(itemId: row.id) } else { itemBody.remaskOnBackground { reveal = false; revealed = [] } }
        }
        // Its vault went away while this page is open (travel mode, left, taken back): nothing of the item stays on screen, and the
        // page closes. Only a vault that was in the list can go: an item shared by itself is in none.
        .onChange(of: app.vaults.contains { $0.id == row.vaultId }) { was, here in
            guard was, !here, app.stage == .unlocked else { return }
            if editing != nil { goneWhileEditing = true; return }   // what is typed there is nowhere else: the page closes after the editor
            vaultGone = true
            Task { try? await Task.sleep(nanoseconds: 400_000_000); close() }   // a sheet on it closes first
        }
        // Deleted or moved in another tab or on another device. The vault counts too: a moved item keeps its id.
        .onChange(of: isGone) { _, gone in
            if gone, width != .narrow, editing == nil, !moving, !vaultGone, app.stage == .unlocked { _ = closePage(page ?? "item:\(row.id)") }
        }
        // An item that somebody shared goes the same way when the share is taken back or travel mode hides it.
        .onReceive(SharedItems.shared.listed) { ids in
            if let by = sharedBy, !ids.contains(by.shareId) { closeShared() }
        }
        // The server tells nobody that a share was taken back: while the page is open the list is asked again.
        .task(id: scenePhase == .active && app.stage == .unlocked && !app.localUnlocked) { await watchShare() }
        .onChange(of: app.localUnlocked) { _, local in if local, sharedBy != nil { closeShared() } }   // offline: this vault holds nothing of others
    }

    /// Every 30 seconds while a shared item is on screen. A read that fails closes nothing.
    private func watchShare() async {
        guard sharedBy != nil, scenePhase == .active, app.stage == .unlocked, !app.localUnlocked else { return }
        let s = app.session
        while !Task.isCancelled {
            let ids: Set<String>? = await Task.detached(priority: .utility) { () -> Set<String>? in
                guard let list = try? Decode.shared(try s.sharedItems()) else { return nil }
                return Set(list.map(\.shareId))
            }.value
            if let ids, !Task.isCancelled, app.session === s, app.stage == .unlocked { SharedItems.shared.keepOnly(ids) }
            try? await Task.sleep(for: .seconds(30))
        }
    }

    private var side: CGFloat { up ? window.fold == nil ? 96 : 80 : tile }
    private var headLayout: AnyLayout {
        if up { return AnyLayout(VStackLayout(spacing: 16)) }
        return typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 14)) : AnyLayout(HStackLayout(spacing: 14))
    }

    /// The websites of the item, without those that a passkey names already.
    private var sites: [String] { item.urls.filter { w in !w.isEmpty && !item.passkeys.contains(where: { w.contains($0.rpId) }) } }

    /// The shortcuts of the open item. They copy what is there at that moment, as the copy button of the field does.
    @ViewBuilder private var keys: some View {
        if let u = credentialUser ?? item.passkeys.first?.userName, !u.isEmpty { KeyButton("Copy username", "u") { copyNow(u, item.passkeys.contains { $0.userName == u } ? "passkey-user" : "field-username") } }
        if let p = credentialPassword { KeyButton("Copy password", "c", [.command, .shift]) { copyNow(p, "field-password") } }
        if let secret = item.firstCode, app.totp(secret) != nil {
            let field = secret == item.totp ? nil : item.allFields.first { $0.kind == "otp" && $0.value == secret }
            let id = field.map { "field-otp-" + $0.name } ?? "field-totp"
            KeyButton("Copy one-time code", "c", [.command, .option]) { if let st = app.totp(secret) { copyNow(st.code, id) } }
        }
        if let w = item.passkeys.first?.rpId ?? sites.first, let url = URL(string: w.contains("://") ? w : "https://\(w)") {
            KeyButton("Open website", "o", [.command, .shift]) { openURL(url) }
        }
        if app.mayWrite, sharedBy == nil, item.type != "account", index.vaults.first(where: { $0.id == row.vaultId })?.canWrite ?? true {
            KeyButton("Delete", .delete) { if !PassKeys.isTyping { confirmDelete = true } }
        }
    }

    private var isGone: Bool {
        index.loaded && sharedBy == nil && !index.all.contains { $0.id == row.id && $0.vaultId == row.vaultId }
            && !app.items.contains { $0.id == row.id && $0.vaultId == row.vaultId }
    }

    /// Beside the list the router lets go of it, everywhere else it goes back.
    private func close() {
        if !closePage(page ?? "item:\(row.id)") { dismiss() }
    }

    private func closeShared() {
        guard !vaultGone, app.stage == .unlocked else { return }
        vaultGone = true
        Task { try? await Task.sleep(nanoseconds: 400_000_000); close() }
    }

    private var itemBody: some View {
        List {
            Section {
                headLayout {
                    Group {
                        if let symbol = headerSymbol { Image(systemName: symbol).foregroundStyle(t.textSecondary) }
                        else { Text(verbatim: String(item.title.prefix(1)).uppercased()) }
                    }
                    .font(up ? .system(size: side * 0.46, weight: .semibold) : .title.weight(.semibold))
                    .frame(width: side, height: side).background(t.tile, in: RoundedRectangle(cornerRadius: up ? side * 0.27 : Radius.xl))
                    .accessibilityHidden(true)   // the title next to it says the same
                    VStack(alignment: up ? .center : .leading, spacing: up ? 8 : 6) {
                        Text(item.title).font(.largeTitle.weight(.bold)).fitLines(2).multilineTextAlignment(up ? .center : .leading)
                            .accessibilityAddTraits(.isHeader)
                        AdaptiveStack(spacing: 6) {
                            pill(!item.hasPasskey ? item.typeLabel : String(localized: "Passkey", comment: "Item type"))
                            vaultPill
                            if home?.role == "viewer" { pill(InviteMap.roleWord("viewer"), icon: "eye").accessibilityIdentifier("can-view-chip") }
                            if item.favorite, sharedBy == nil { pill(String(localized: "Favorite", comment: "Chip on an item that is a favorite"), icon: "star.fill").accessibilityIdentifier("favorite-chip") }
                        }
                    }
                }
                .frame(maxWidth: up ? .infinity : nil).padding(.top, up ? window.fold == nil ? 40 : 8 : 0).padding(.bottom, up ? 12 : 0)
                .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
            }
            if let by = sharedBy {
                Section {
                    Text("\(senderLabel(by.fromEmail)) shared this item with you. You can look at it and copy from it.", comment: "Item page of an item somebody shared; the sender's email address")
                        .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                        .listRowBackground(Color.clear).accessibilityIdentifier("shared-item-from")
                }
            }
            if !item.passkeys.isEmpty {
                Section {
                    Text("Passkey", comment: "Heading of the section with the item's passkeys").font(.headline)
                        .accessibilityAddTraits(.isHeader).accessibilityIdentifier("passkey-section")
                        .listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 4, leading: 4, bottom: 0, trailing: 4))
                }
                ForEach(item.passkeys, id: \.id) { passkeyBlock($0) }
            }
            if item.type == "card" { cardPreview }
            if let u = credentialUser, !item.passkeys.contains(where: { $0.userName == u }) { fieldRow(String(localized: "Username"), u, id: "field-username", copy: u, icon: u.contains("@") ? "envelope" : "person") }
            if let p = credentialPassword {
                fieldRow(String(localized: "Password"), reveal ? p : String(repeating: "•", count: min(max(p.count, 8), 16)),
                         mono: true, id: "field-password", copy: p, hidden: !reveal) {
                    IconButton(systemName: reveal ? "eye.slash" : "eye", label: reveal ? Text("Hide password") : Text("Show password"), id: "reveal") { reveal.toggle() }.hoverEffect(.highlight)
                }
            }
            if let secret = item.totp {
                codeRow(String(localized: "One-time code"), secret: secret, id: "field-totp", newCodeLabel: true)
            }
            ForEach(shownFields) { f in itemFieldRow(f, id: "field-\(f.name)") }
            ForEach(item.sections) { s in
                let fs = s.fields.filter { !$0.value.isEmpty }
                if !fs.isEmpty {
                    if !s.name.isEmpty {
                        Section {
                            Text(verbatim: s.name).font(.headline)
                                .accessibilityAddTraits(.isHeader).accessibilityIdentifier("section-\(s.name)")
                                .listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 4, leading: 4, bottom: 0, trailing: 4))
                        }
                    }
                    ForEach(fs) { f in itemFieldRow(f, id: "field-\(s.name)-\(f.name)") }
                }
            }
            ForEach(Array(sites.enumerated()), id: \.offset) { n, w in
                fieldRow(String(localized: "Website"), w.replacingOccurrences(of: "https://", with: ""), mono: true, id: n == 0 ? "field-url" : "field-url-\(n)", copy: w) {
                    if let url = URL(string: w.contains("://") ? w : "https://\(w)") { openLink(url) }
                }
            }
            if item.type == "login" {
                LinkedAppsSection(apps: item.apps, canUnlink: sharedBy == nil && (index.vaults.first { $0.id == row.vaultId }?.canWrite ?? true)) { a in
                    await app.unlinkApp(row, appId: a.id)
                }
            }
            if !item.notes.isEmpty {
                if item.type == "note" {
                    Section {
                        Text(item.notes).font(.body).frame(maxWidth: .infinity, alignment: .leading)
                            .textSelection(.enabled).accessibilityIdentifier("field-notes")
                            .listRowBackground(t.card)
                    }
                } else { fieldRow(String(localized: "Notes"), item.notes, id: "field-notes", copy: item.notes) }
            }
            if !item.attachments.isEmpty {   // pass-ios-launch 124: AttachmentViews.swift
                if sharedBy != nil { sharedFiles }
                else { AttachmentRows(row: row, files: item.attachments, canWrite: index.vaults.first { $0.id == row.vaultId }?.canWrite ?? true) }
            }
            Section {
                VStack(alignment: up ? .center : .leading, spacing: 6) {
                    if item.type == "note" { Text("Edited \(date(item.updated))", comment: "Item footer; a date and time") }
                    else if item.passkeys.isEmpty {
                        (up ? AnyLayout(HStackLayout(spacing: 6)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 6))) {
                            Text("Created \(date(item.created))", comment: "Item footer; a date and time")
                            if up { Text(verbatim: "·").accessibilityHidden(true) }
                            Text("Changed \(date(item.updated))", comment: "Item footer; a date and time")
                        }
                    }
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Image(systemName: "shield").foregroundStyle(up ? t.textSecondary : t.accentDeep).accessibilityHidden(true)
                        Text("Encrypted on this device. Beebeeb can't read this item.").font(up ? .footnote : .caption).fitLines().minimumScaleFactor(0.8)
                    }.padding(.top, 4)
                }.font(up ? .footnote : .caption.monospaced()).foregroundStyle(t.textSecondary).frame(maxWidth: up ? .infinity : nil)
                    .listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 4, leading: 20, bottom: 4, trailing: 20))
            }
        }
        .listStyle(.insetGrouped).scrollContentBackground(.hidden)
        .bbColumn((item.type == "note" ? 680 : 560) + (up ? 40 : 0))   // the list keeps 20 at each side of its cards
        .background { if onScreen { keys } }
        .onAppear { onScreen = true }.onDisappear { onScreen = false }
        .background(t.bg).navigationBarTitleDisplayMode(.inline).toolbar(width == .side ? .automatic : .hidden, for: .tabBar).listSectionSpacing(2).environment(\.defaultMinListRowHeight, 40)   // system back button: keeps the edge-swipe pop
        .background { if warming { editorWarmUp } }
        .task {   // once per run, after the item has settled; never while an edit is open
            guard sharedBy == nil else { return }   // a shared item has no editor
            guard !EditorWarmUp.done else { return }
            try? await Task.sleep(nanoseconds: 700_000_000)
            guard !Task.isCancelled, !EditorWarmUp.done, editing == nil else { return }
            EditorWarmUp.done = true
            warming = true
            try? await Task.sleep(nanoseconds: 400_000_000)
            warming = false
        }
        #if DEBUG
        .task(id: row.id) { await editBench() }
        #endif
        .task(id: row.id) {
            guard sharedBy == nil else { return }
            let s = app.session, v = row.vaultId, id = row.id
            lastUsedAt = await Task.detached { LoginUsage.load(session: s, vaultId: v).lastUsed(itemId: id) }.value
        }
        .toolbar {
            // On an ended plan too: the page then only shows who has the item, to stop sharing it.
            if sharedBy == nil, home?.canShareItems ?? true {
                ToolbarItem(placement: .primaryAction) {
                    Button { if PassKeys.isFree { app.focusNow(vaultOf: row); sharing = true } } label: { Image(systemName: "point.3.connected.trianglepath.dotted") }
                        .keyboardShortcut(onScreen ? KeyboardShortcut("s", modifiers: [.command, .shift]) : nil)
                        .foregroundStyle(t.text).accessibilityIdentifier("share").accessibilityLabel("Share")
                }
            }
            if sharedBy == nil {
                ToolbarItem(placement: .primaryAction) {
                    if mayEdit {
                        Menu {
                            Button("Edit", systemImage: "pencil") { openEditor() }.accessibilityIdentifier("edit")
                            if row.canFavorite(app.vaults) {
                                Button(item.favorite ? "Remove from favorites" : "Add to favorites", systemImage: item.favorite ? "star.slash" : "star") {
                                    Task { await app.tell(await app.setFavorite(row, on: !item.favorite)) }
                                }.accessibilityIdentifier("favorite-toggle")
                            }
                            if item.type != "account", index.vaults.filter(\.canWrite).count > 1 {
                                Button("Move to vault...", systemImage: "folder") { moving = true }.accessibilityIdentifier("move-to-vault")
                            }
                            if item.type != "account", home?.canWrite ?? true { Button("Delete", systemImage: "trash", role: .destructive) { confirmDelete = true }.accessibilityIdentifier("delete") }
                        } label: { Image(systemName: "ellipsis") }.foregroundStyle(t.text).accessibilityIdentifier("item-menu").accessibilityLabel("More")
                    }
                }
            }
            if mayEdit {
                ToolbarItem(placement: .primaryAction) {
                    Button("Edit") { if PassKeys.isFree { openEditor() } }.keyboardShortcut(onScreen ? KeyboardShortcut("e") : nil).foregroundStyle(t.text).accessibilityIdentifier("edit-header")
                }
            }
        }
        .bbSheet(isPresented: $sharing) { ShareSheet(row: row).environmentObject(app).environmentObject(shares).bbSheetSize() }
        .bbSheet(isPresented: $moving) { MoveToVaultSheet(row: row) { close() }.environmentObject(app).bbSheetSize() }
        // NUI-Sheets: the editor is a large sheet with its own NavigationStack (Cancel, Save); a dirty one asks before it goes.
        .bbSheet(item: $editing.asIdentified, onDismiss: showSavedAsNew) { box in
            NavigationStack { ItemEditor(draft: box.draft) }.paywallAboveSheet()
                .environment(\.savedAsNew) { savedAsNew = $0 }
                .environmentObject(app).presentationDetents([.large])
            .bbSheetSize()
        }
        .bbSheet(isPresented: $confirmDelete) {
            DeleteSheet(title: String(localized: "Delete \(item.title)?", comment: "Title of the delete sheet; the item's title"),
                        message: TrashCopy.confirm(local: app.localUnlocked),
                        action: String(localized: "Delete item"), id: "confirm-delete") {
                confirmDelete = false
                app.focusNow(vaultOf: row)
                Task { if await app.trash(row) { close() } else { await app.tell(false) } }
            } cancel: { confirmDelete = false }
            .bbSheetSize()
        }
        .bbSheet(isPresented: Binding(get: { deletingPasskey != nil }, set: { if !$0 { deletingPasskey = nil } })) {
            DeleteSheet(title: String(localized: "Delete this passkey?"),
                        message: deletingPasskey.map { String(localized: "You will not be able to sign in with it on \($0.rpId) any more. The login stays.", comment: "Delete passkey sheet; the website") }
                            ?? String(localized: "You will not be able to sign in with it on this site any more. The login stays."),
                        action: String(localized: "Delete passkey"), id: "confirm-delete-passkey") {
                if let p = deletingPasskey { Task { await app.tell(await app.deletePasskey(row, passkeyId: p.id)) } }
                deletingPasskey = nil
            } cancel: { deletingPasskey = nil }
            .bbSheetSize()
        }
    }

    /// Edit opens at once from the item on screen: no pull, no parse, no spinner. The editor reads the stored copy
    /// for the save after it shows.
    private func openEditor() {
        EditorOpenClock.tap()
        app.focusNow(vaultOf: row)   // beside the page another vault can have been opened since
        editing = EditorDraft.make(item: item, itemId: row.id, vaultId: row.vaultId)
        EditorOpenClock.mark("draft-made")
    }

    /// "Save as new item" in the editor: this screen's item is gone, so on to the new one, else back to the list.
    private func showSavedAsNew() {
        if goneWhileEditing {
            goneWhileEditing = false
            if !app.vaults.contains(where: { $0.id == row.vaultId }) { vaultGone = true; savedAsNew = nil; close(); return }
        }
        guard let id = savedAsNew else { return }
        savedAsNew = nil
        if let show = onSavedAsNew, let new = (app.items + index.all).first(where: { $0.id == id }) { show(new) } else { close() }
    }

    /// EditorWarmUp: the editor of this item, laid out full size, invisible, untouchable and out of the accessibility tree.
    private var editorWarmUp: some View {
        NavigationStack { ItemEditor(draft: EditorDraft.make(item: item, itemId: row.id, vaultId: row.vaultId), warmUp: true) }
            .environmentObject(app)
            .opacity(0).allowsHitTesting(false).accessibilityHidden(true)
    }

    #if DEBUG
    /// `-BBEditBench <wait s>`: opens and closes the editor 4 times without a UI test attached (the driver navigates
    /// here, ends, and the opens run after it is gone), so the editor-open log lines carry no XCUITest work.
    private func editBench() async {
        let wait = UserDefaults.standard.integer(forKey: "BBEditBench")
        guard wait > 0 else { return }
        try? await Task.sleep(nanoseconds: UInt64(wait) * 1_000_000_000)
        for _ in 0..<4 {
            if Task.isCancelled { return }
            openEditor()
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            editing = nil
            try? await Task.sleep(nanoseconds: 2_500_000_000)
        }
    }
    #endif

    private func spaced(_ c: String) -> String {
        c.count == 6 ? "\(c.prefix(3)) \(c.suffix(3))" : c
    }
    private static let dateFormatter: DateFormatter = {
        let f = DateFormatter(); f.dateFormat = "d MMM yyyy, HH:mm"; return f
    }()
    func date(_ ms: Int64) -> String {
        Self.dateFormatter.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
    /// The row's own vault: its name, in its icon and colour (VaultBadge's), not the selected vault's.
    @ViewBuilder private var vaultPill: some View {
        if sharedBy != nil {
            pill(String(localized: "Shared with you", comment: "Chip on an item that somebody shared by itself"), icon: "person.2").accessibilityIdentifier("shared-chip")
        } else if let v = index.vault(of: row) ?? app.vaults.first(where: { $0.id == row.vaultId }) {
            let c = VaultColor.of(v)
            HStack(spacing: 3) {
                Image(systemName: VaultIcon.of(v).symbol).font(.caption2).foregroundStyle(c.fg(t)).accessibilityHidden(true)
                Text(v.name)
            }.font(up ? .subheadline.weight(.medium) : .caption.weight(.medium)).padding(.horizontal, up ? 12 : 8).padding(.vertical, up ? 4 : 3)
                .background(c.tint(t), in: Capsule())
                .accessibilityElement(children: .ignore).accessibilityLabel(v.name)
                .accessibilityIdentifier("vault-chip")
        } else {
            pill(app.selected?.name ?? String(localized: "Personal", comment: "Name of the default vault"), icon: "lock")
        }
    }
    /// The files of a shared item, by name and size: reading one needs the vault, which this person does not have.
    private var sharedFiles: some View {
        Section {
            ForEach(item.attachments) { f in
                HStack(spacing: 12) {
                    Image(systemName: "paperclip").foregroundStyle(t.textSecondary).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: f.name).font(.body).foregroundStyle(t.text).fitLines(3).multilineTextAlignment(.leading)
                        Text(verbatim: EditorAttachments.sizeText(f.size)).font(.footnote).foregroundStyle(t.textSecondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .accessibilityElement(children: .combine).accessibilityIdentifier("shared-file-\(f.name)")
                .listRowBackground(up ? t.card : t.field).listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
            }
        } header: {
            Text("Attachments", comment: "Heading of an item's files").font(.footnote).fontWeight(.regular)
                .foregroundStyle(t.textSecondary).textCase(nil).accessibilityAddTraits(.isHeader)
        } footer: {
            Text("Files can't be opened from a shared item.", comment: "Under the files of an item somebody shared by itself")
        }
    }
    private func pill(_ s: String, icon: String? = nil) -> some View {
        HStack(spacing: 3) {
            if let icon { Image(systemName: icon).font(.caption2).accessibilityHidden(true) }
            Text(s)
        }.font(up ? .subheadline.weight(.medium) : .caption.weight(.medium)).padding(.horizontal, up ? 12 : 8).padding(.vertical, up ? 4 : 3)
            .background(t.badge, in: Capsule())
    }
    /// One row of a one-time code: the code ticking, the seconds left and a copy that copies the code, never the secret.
    /// `newCodeLabel`: the own code says how long until the next one in its last seconds; a field keeps its own name.
    @ViewBuilder private func codeRow(_ label: String, secret: String, id: String, newCodeLabel: Bool = false) -> some View {
        CodeRow(state: { app.totp(secret) }) { st in
            let last = st.remaining <= 3
            fieldRow(newCodeLabel && last ? String(localized: "New code in \(st.remaining) s", comment: "Label of the one-time code in its last seconds; s is seconds") : label,
                     spaced(st.code), mono: true, id: id, copy: st.code, copyFirst: true) {
                Text(verbatim: "\(st.remaining)").font(.caption.weight(.semibold)).frame(width: ring, height: ring)
                    .accessibilityLabel(Text("^[\(st.remaining) second](inflect: true) left", comment: "VoiceOver: time before the one-time code changes"))
                    .overlay(Circle().stroke(t.textQuaternary.opacity(0.4), lineWidth: 2))
                    .overlay(Circle().trim(from: 0, to: Double(st.remaining) / Double(max(st.period, 1)))
                        .stroke(last ? t.redText : t.text, style: StrokeStyle(lineWidth: 2, lineCap: .round)).rotationEffect(.degrees(-90)))
            }
        }
    }

    /// `label` is already localised (or the user's own field name). VoiceOver reads the value element as "<label>, <value>";
    /// `hidden`: the value is a row of dots, read as "Hidden".
    /// One row of an item's field: a secret (password, PIN, one-time code, private key) is dotted until its eye is on.
    /// A field of the kind "otp" that holds a secret the code reader is read by: its code ticks under the field's own name,
    /// with no eye; can't it be read, it stays hidden as before.
    @ViewBuilder private func itemFieldRow(_ f: ItemField, id: String) -> some View {
        let secret = f.isSecret
        let hide = secret && !revealed.contains(f.id)
        let name = item.type == "card" ? Self.cardLabel(f.name) : f.name
        if f.kind == "otp", app.totp(f.value) != nil {
            codeRow(name, secret: f.value, id: "field-otp-\(f.name)")
        } else {
            fieldRow(name, hide ? String(repeating: "•", count: item.type == "card" ? min(f.value.count, 16) : min(max(f.value.count, 8), 16)) : f.value,
                     mono: secret || f.kind == "month" || f.kind == "ssh_public", id: id, copy: f.value,
                     icon: f.kind == "month" ? "calendar" : nil, hidden: hide) {
                if secret {
                    IconButton(systemName: hide ? "eye" : "eye.slash",
                               label: hide ? Text("Show \(name)", comment: "VoiceOver: reveal a hidden field; the field's name") : Text("Hide \(name)", comment: "VoiceOver: mask a field again; the field's name"),
                               id: "reveal-\(f.name)") { if revealed.contains(f.id) { revealed.remove(f.id) } else { revealed.insert(f.id) } }.hoverEffect(.highlight)
                }
            }
        }
    }

    private func fieldRow(_ label: String, _ value: String, mono: Bool = false, id: String, copy: String? = nil, icon: String? = nil, copyFirst: Bool = false,
                          hidden: Bool = false, @ViewBuilder extra: () -> some View = { EmptyView() }) -> some View {
        Section {
            HStack(spacing: 12) {
                if let icon { Image(systemName: icon).foregroundStyle(t.textSecondary).accessibilityHidden(true) }
                Text(value).font(mono ? .bbMono : .body).frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityLabel(label)
                    .accessibilityValue(hidden ? String(localized: "Hidden", comment: "VoiceOver: a masked secret") : value)
                    .accessibilityIdentifier(id)
                if copyFirst { copyControl(copy, id, label) }
                extra().foregroundStyle(t.textSecondary)
                if !copyFirst { copyControl(copy, id, label) }
            }
            .frame(minHeight: up ? window.fold == nil ? 42 : 36 : nil)
            .listRowBackground(up ? t.card : t.field).listRowInsets(EdgeInsets(top: 8, leading: up ? 18 : 16, bottom: 8, trailing: up ? 18 : 16))
        } header: {
            // The frames' field label: small, regular weight, as written.
            Text(label).font(up ? .subheadline : .footnote).fontWeight(.regular).foregroundStyle(t.textSecondary).textCase(nil)
        }
    }
}

extension ItemView {
    /// PI-18: a saved passkey. Website, user, created, and and how it is stored.
    func passkeyBlock(_ p: PassPasskey) -> some View {
        Group {
            fieldRow(String(localized: "Website"), p.rpId, mono: true, id: "passkey-rp", copy: p.rpId) {
                if let url = URL(string: "https://\(p.rpId)") { openLink(url) }
            }
            fieldRow(String(localized: "Username"), p.userName, id: "passkey-user", copy: p.userName, icon: p.userName.contains("@") ? "envelope" : "person")
            fieldRow(String(localized: "Created", comment: "Label of the date a passkey was made"), date(p.created), mono: true, id: "passkey-created", copy: date(p.created), icon: "calendar")
            if let used = lastUsedAt {
                let d = date(Int64(used.timeIntervalSince1970 * 1000))
                fieldRow(String(localized: "Last used", comment: "Label of the date a passkey was last used"), d, mono: true, id: "passkey-last-used", copy: d, icon: "calendar")
            }
            // PI-18: the card and the button draw their own shape with 8 pt above (the list's section spacing is 2).
            if sharedBy == nil {   // an item somebody shared is not under this person's vault key
            Section {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "shield").foregroundStyle(t.accentDeep).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Stored encrypted").font(.subheadline.weight(.semibold))
                    Text("The passkey's private key is encrypted with your vault key. Beebeeb can't use it or read it.")
                        .font(.footnote).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 16).padding(.vertical, Space.md)
            .background(t.accent.opacity(0.18), in: RoundedRectangle(cornerRadius: Radius.xl))
            .accessibilityElement(children: .combine)
            .padding(.top, Space.sm)
            .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
            }
            }
            Section {
                if mayEdit {
                    Button(role: .destructive) { deletingPasskey = p } label: {
                        Label("Delete passkey", systemImage: "trash").font(.body.weight(.bold)).frame(maxWidth: .infinity).padding(.vertical, 12)
                            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(t.separatorStrong, lineWidth: 1))
                    }.buttonStyle(.plain).foregroundStyle(t.redText).padding(.top, Space.sm).listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                        .accessibilityIdentifier("delete-passkey")
                }
            }
        }
    }

    /// The stored names of a card's fields, as the frames label them.
    static func cardLabel(_ name: String) -> String {
        switch name {
        case "Number": return String(localized: "Card number")
        case "CVC": return String(localized: "Security code")
        case "Cardholder": return String(localized: "Cardholder")
        case "Expiry": return String(localized: "Expiry", comment: "Card expiry date")
        case "PIN": return String(localized: "PIN")
        default: return name
        }
    }

    /// The link glyph of a website row: opens the site in the browser.
    func openLink(_ url: URL) -> some View {
        Link(destination: url) { Image(systemName: "link").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
            .buttonStyle(.borderless).hoverEffect(.highlight).padding(typeSize.isAccessibilitySize ? 0 : -11)
            .accessibilityLabel("Open website")
    }

    /// PI-16: the card preview block: title, masked number, holder and expiry.
    var cardPreview: some View {
        Section {
            VStack(alignment: .leading, spacing: Space.lg) {
                HStack {
                    Text(item.title).font(.headline)
                    Spacer()
                    Image(systemName: "creditcard").foregroundStyle(t.textSecondary)
                }
                Text(verbatim: "•••• •••• •••• \(cardNumber(item).map { String($0.suffix(4)) } ?? "••••")").font(.bbMono)
                HStack {
                    Text((item.field("Cardholder") ?? "").uppercased()).font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                    Spacer()
                    Text(item.field("Expiry") ?? "").font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                }
            }
            .padding(.vertical, Space.xs).listRowBackground(t.card)
            .shadow(color: .black.opacity(0.08), radius: 6, y: 2)
            .accessibilityElement(children: .ignore).accessibilityLabel(cardSpoken).accessibilityIdentifier("card-preview")
        }
    }

    /// What VoiceOver reads for the card preview: the title, the last digits one by one, the holder and the expiry.
    private var cardSpoken: String {
        let holder = item.field("Cardholder") ?? "", expiry = item.field("Expiry") ?? ""
        guard let n = cardNumber(item) else { return item.title }
        let digits = n.suffix(4).map(String.init).joined(separator: " ")
        return String(localized: "\(item.title), card ending in \(digits). \(holder) \(expiry)", comment: "VoiceOver: the card preview; title, last 4 digits, cardholder, expiry")
    }

    /// Gone from the clipboard after a minute, and never on another device.
    func copyNow(_ copy: String, _ id: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: copy]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copiedId = id
        UIAccessibility.post(notification: .announcement, argument: String(localized: "Copied"))
        Task { try? await Task.sleep(nanoseconds: 4_000_000_000); if copiedId == id { copiedId = nil } }
    }

    /// PI-04e: after a copy the button turns into a check and a "Copied" pill shows for four seconds.
    /// `label` is the field's name, for the spoken "Copy <name>".
    @ViewBuilder func copyControl(_ copy: String?, _ id: String, _ label: String) -> some View {
        if let copy {
            if copiedId == id {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark").foregroundStyle(t.textSecondary).accessibilityHidden(true)
                    HStack(spacing: 4) { Image(systemName: "checkmark").accessibilityHidden(true); Text("Copied") }.font(.footnote.weight(.semibold)).foregroundStyle(t.greenText)
                        .padding(.horizontal, 10).padding(.vertical, 4).background(t.green.opacity(0.15), in: Capsule())
                        .accessibilityIdentifier("copied-pill")
                }
            } else {
                IconButton(systemName: "doc.on.doc", label: Text("Copy \(label)", comment: "VoiceOver: the copy button of a field; the field's name"), id: "copy-\(id)") {
                    copyNow(copy, id)
                }
                .hoverEffect(.highlight)
                .foregroundStyle(t.textSecondary)
            }
        }
    }
}

struct DraftBox: Identifiable { let draft: Draft; var id: String { draft.itemId } }
extension Binding where Value == Draft? {
    /// A sheet(item:) binding for an optional draft.
    var asIdentified: Binding<DraftBox?> {
        Binding<DraftBox?>(get: { wrappedValue.map { DraftBox(draft: $0) } }, set: { if $0 == nil { wrappedValue = nil } })
    }
}

/// PI-20: the bottom confirm sheet: title, message, a filled red action with a trash icon, and Cancel.
struct DeleteSheet: View {
    @Environment(\.theme) private var t
    let title: String, message: String, action: String, id: String
    let confirm: () -> Void
    let cancel: () -> Void
    init(title: String, message: String, action: String, id: String, confirm: @escaping () -> Void, cancel: @escaping () -> Void) {
        self.title = title; self.message = message; self.action = action; self.id = id; self.confirm = confirm; self.cancel = cancel
    }
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        // The frame's sheet is 320 pt. At the accessibility text sizes it takes the full height and scrolls.
        ScrollView { content }
            .scrollBounceBehavior(.basedOnSize)
            .background(t.bg.ignoresSafeArea())
            .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.height(320)]).presentationDragIndicator(.visible)
    }
    private var content: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text(title).font(.title2.weight(.bold)).accessibilityAddTraits(.isHeader)
            Text(message).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            Button(action: confirm) {
                Label(action, systemImage: "trash")
            }.buttonStyle(.mainDanger).accessibilityIdentifier(id).padding(.top, Space.sm)
            Button(action: cancel) {
                Text("Cancel").font(.body.weight(.semibold)).foregroundStyle(t.text)
                    .frame(maxWidth: .infinity, minHeight: 50).background(t.card, in: RoundedRectangle(cornerRadius: Radius.main))
                    .overlay(RoundedRectangle(cornerRadius: Radius.main).strokeBorder(t.separatorStrong, lineWidth: 1))
            }.buttonStyle(.plain).accessibilityIdentifier("cancel-delete")
        }
        .padding(.horizontal, Space.lg).padding(.top, Space.xl)
        .frame(maxWidth: .infinity, alignment: .top)
    }
}

#if DEBUG
extension AppModel {
    /// `-BBDebugStage usage-roundtrip`: record a use, save, lock, unlock, load. Logs only ok or FAIL.
    func debugUsageRoundtrip() async {
        if !localExists(storage: GroupStorage.shared) { GroupStorage.seedDebugVault() }
        _ = await localUnlockPassword("debug-pw-1234")
        guard localUnlocked, let v = selected else { NSLog("usage roundtrip FAIL"); return }
        let vault = v.id, page = SitePage(host: "roundtrip.example.com", path: "/a")
        let at = Date(timeIntervalSince1970: Double(Int64(Date().timeIntervalSince1970 * 1000)) / 1000)
        var u = LoginUsage(vaultId: vault)
        u.record(itemId: "roundtrip-item", page: page, at: at)
        u.save(session: session, vaultId: vault)
        lock()
        _ = await localUnlockPassword("debug-pw-1234")
        guard localUnlocked, selected?.id == vault else { NSLog("usage roundtrip FAIL"); return }
        let back = LoginUsage.load(session: session, vaultId: vault)
        let ok = back.lastUsed(itemId: "roundtrip-item", page: page) == at && back.lastUsed(itemId: "roundtrip-item", host: page.host) == at
        LoginUsage.removeAll()
        NSLog(ok ? "usage roundtrip ok" : "usage roundtrip FAIL")
    }
}
#endif


/// PI-03b: seven grey placeholder rows in one card while the vault loads after unlock.
private struct LoadingRows: View {
    @Environment(\.theme) private var t
    private static let widths: [(CGFloat, CGFloat)] = [(0.5, 0.3), (0.35, 0.38), (0.6, 0.22), (0.4, 0.32), (0.5, 0.26), (0.34, 0.34), (0.55, 0.3)]
    var body: some View {
        ForEach(Array(Self.widths.enumerated()), id: \.offset) { _, w in
            HStack(spacing: Space.md) {
                RoundedRectangle(cornerRadius: Radius.md).fill(t.tile).frame(width: 30, height: 30)
                GeometryReader { g in
                    VStack(alignment: .leading, spacing: 8) {
                        Capsule().fill(t.tile).frame(width: g.size.width * w.0, height: 10)
                        Capsule().fill(t.tile).frame(width: g.size.width * w.1, height: 10)
                    }.frame(maxHeight: .infinity, alignment: .center)
                }.frame(height: 34)
            }
            .padding(.vertical, 4)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("Loading your vault", comment: "VoiceOver label of the placeholder rows while the vault loads"))
        .accessibilityIdentifier("vault-loading")
    }
}

/// Memoised list work. Not observed: `snapshot` is called from `body` and recomputes only when an input changed.
/// Search matches what `localizedCaseInsensitiveContains` matched per field (case folded in the current locale,
/// diacritics kept), against one prepared text per item, built when the items change.
final class VaultListCache {
    struct Snapshot {
        var typed: [VaultItem] = []
        var filtered: [VaultItem] = []
        var groups: [(String, [VaultItem])] = []
        /// The Beebeeb Pass entry: first row, above the letter groups, in every list that shows it.
        var pinned: [VaultItem] = []
        var reusedCount = 0
    }
    private struct Key: Equatable { var items: [VaultItem]; var query: String; var chip: String; var typeFilter: String }
    private var key: Key?
    private var snap = Snapshot()
    private var itemsKey: [VaultItem]?
    private var haystacks: [String] = []
    private var reused = 0

    /// Section letter of a title: the first character upper-cased as a String ("ß" gives "SS"), "#" when it is not a letter.
    static func groupKey(_ title: String) -> String {
        guard let c = title.first, c.isLetter else { return "#" }
        return String(c).uppercased()
    }
    private static func fold(_ s: String) -> String { s.folding(options: .caseInsensitive, locale: .current) }

    private static func typeOK(_ i: VaultItem, _ f: String) -> Bool {
        switch f {
        case "": return true
        case "passkey": return i.item.hasPasskey
        default: return i.item.type == f
        }
    }
    private static func chipOK(_ i: VaultItem, _ chip: String) -> Bool {
        switch chip {
        case "Logins": return i.item.type == "login"
        case "Notes": return i.item.type == "note"
        case "Servers": return i.item.type == "server" || i.item.type == "ssh" || i.item.type == "api_credential"
        case "Cards": return i.item.type == "card"
        case "Passkeys": return i.item.hasPasskey
        default: return true
        }
    }
    private static func slowMatch(_ i: VaultItem, _ q: String) -> Bool {
        i.item.title.localizedCaseInsensitiveContains(q) || i.subtitle.localizedCaseInsensitiveContains(q)
            || (i.item.username ?? "").localizedCaseInsensitiveContains(q)
            || i.item.urls.contains { $0.localizedCaseInsensitiveContains(q) }
            || i.item.passkeys.contains { $0.rpId.localizedCaseInsensitiveContains(q) }
            || i.item.allFields.contains { $0.name.localizedCaseInsensitiveContains(q) }
    }

    func snapshot(items: [VaultItem], query: String, chip: String, typeFilter: String) -> Snapshot {
        let k = Key(items: items, query: query, chip: chip, typeFilter: typeFilter)
        if k == key { return snap }
        if itemsKey != items {
            itemsKey = items
            haystacks = items.map { i in
                ([i.item.title, i.subtitle, i.item.username ?? ""] + i.item.urls + i.item.passkeys.map(\.rpId) + i.item.allFields.map(\.name))
                    .map(Self.fold).joined(separator: "\n")
            }
            let pw = items.compactMap { $0.item.password }.filter { !$0.isEmpty }
            reused = Dictionary(grouping: pw, by: { $0 }).values.filter { $0.count > 1 }.reduce(0) { $0 + $1.count }
        }
        var s = Snapshot()
        s.reusedCount = reused
        s.typed = items.filter { Self.typeOK($0, typeFilter) }
        if query.isEmpty {
            s.filtered = s.typed
        } else if query.contains("\n") {
            s.filtered = items.filter { Self.chipOK($0, chip) && Self.slowMatch($0, query) }   // a newline would match across fields
        } else {
            let q = Self.fold(query)
            s.filtered = items.indices.compactMap { n in
                Self.chipOK(items[n], chip) && haystacks[n].contains(q) ? items[n] : nil
            }
        }
        s.pinned = s.typed.filter { $0.item.type == "account" }
        s.filtered = s.filtered.filter { $0.item.type == "account" } + s.filtered.filter { $0.item.type != "account" }
        s.groups = Dictionary(grouping: s.filtered.filter { $0.item.type != "account" }) { Self.groupKey($0.item.title) }
            .sorted { $0.key < $1.key }
        key = k; snap = s
        return s
    }
}

/// The id of VaultListView's share-refresh task: it restarts when the stage turns unlocked or the vault changes.
private struct ReadyKey: Equatable { let unlocked: Bool; let vault: String? }
