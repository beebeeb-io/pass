import BeebeebWide
import SwiftUI
import os

/// While an unlock runs (password, Face ID, link), `MainTabs` is built behind the lock screen, empty, invisible, out of reach
/// of taps and VoiceOver, so the first frame after the derivation is not the cost of building it. It holds no item: `items`
/// is empty until the unlock ends, and a failed unlock or a lock drops the built tabs (App.swift).
@MainActor
final class PrebuiltTabs: ObservableObject {
    @Published var building = false
}

/// The tabs of the unlocked app: Home, Vaults, Health and the search tab (the system's round search button beside the tab
/// bar). Raw values are the DEBUG `BBDebugTab` numbers; 3 is not a tab ("open Settings on Home").
enum MainTab: Int, CaseIterable {
    case home = 0, vaults = 1, health = 2, search = 4

    var title: LocalizedStringKey {
        switch self { case .home: "Home"; case .vaults: "Vaults"; case .health: "Health"; case .search: "Search" }
    }
    var symbol: String {
        switch self { case .home: "house"; case .vaults: "list.bullet.rectangle"; case .health: "shield"; case .search: "magnifyingglass" }
    }
    var identifier: String {
        switch self { case .home: "tab-home"; case .vaults: "tab-vaults"; case .health: "tab-health"; case .search: "search-button" }
    }
}

/// The AppModel by reference, WITHOUT observing it. A tab that only calls the model from actions (or reads its plain,
/// unpublished fields) takes this instead of `@EnvironmentObject`, so the hidden tabs stop re-running their bodies on every
/// AppModel publish (measured, pass-ios-items-autofill 09: Health 10 body runs in one flow, each a layout pass of the tab).
struct AppHandle: @unchecked Sendable { let model: AppModel? }
private struct AppHandleKey: EnvironmentKey { static let defaultValue = AppHandle(model: nil) }
extension EnvironmentValues {
    var appHandle: AppHandle {
        get { self[AppHandleKey.self] }
        set { self[AppHandleKey.self] = newValue }
    }
}

/// Switches the main tab from inside a tab (Home's score row opens Health). MainTabs sets it; the default does nothing.
struct SelectTabAction {
    let action: @MainActor (MainTab) -> Void
    init(_ action: @escaping @MainActor (MainTab) -> Void = { _ in }) { self.action = action }
    @MainActor func callAsFunction(_ tab: MainTab) { action(tab) }
}

private struct SelectTabKey: EnvironmentKey { static let defaultValue = SelectTabAction() }
extension EnvironmentValues {
    var selectTab: SelectTabAction {
        get { self[SelectTabKey.self] }
        set { self[SelectTabKey.self] = newValue }
    }
}

/// Opens "Turn on sync" or "Finish setup" from a "needs sync" card or Settings. The card goes when the upload is finished (`localUnlocked`
/// turns false), so the sheet hangs on a view that stays: MainTabs, or the Share sheet for its own card. The default does nothing.
enum SyncSheet: Identifiable { case turnOn, finishSetup; var id: Self { self } }
struct OpenSyncAction {
    let action: @MainActor (SyncSheet) -> Void
    init(_ action: @escaping @MainActor (SyncSheet) -> Void = { _ in }) { self.action = action }
    @MainActor func callAsFunction(_ sheet: SyncSheet) { action(sheet) }
}

private struct OpenSyncKey: EnvironmentKey { static let defaultValue = OpenSyncAction() }
extension EnvironmentValues {
    var openSync: OpenSyncAction {
        get { self[OpenSyncKey.self] }
        set { self[OpenSyncKey.self] = newValue }
    }
}

/// Hosts the sheets of the "needs sync" cards inside `content`.
struct SyncSheetHost: ViewModifier {
    @State private var sheet: SyncSheet?
    private let onDismiss: () -> Void
    init(onDismiss: @escaping () -> Void = {}) { self.onDismiss = onDismiss }
    func body(content: Content) -> some View {
        content
            .environment(\.openSync, OpenSyncAction { sheet = $0 })
            .sheet(item: $sheet, onDismiss: onDismiss) { s in
                Group {
                    switch s {
                    case .turnOn: TurnOnSyncSheet()
                    case .finishSetup: FinishSetupSheet()
                    }
                }
                .bbSheetSize()
            }
    }
}

/// Root of the unlocked app (NUI-Root): the system `TabView` with Home, Vaults and Health and the search tab. Every tab is a list with what is open
/// from it (`BBListDetail`): one stack on a phone, both beside each other in a wide window. The router knows what is open.
struct MainTabs: View {
    #if DEBUG
    @StateObject private var router = PassRouter(tab: MainTabs.debugTab())   // po-i13: BBDebugTab 0-2 a tab, 3 Settings on Home, 4 Search
    #else
    @StateObject private var router = PassRouter()
    #endif
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var exchange = CredentialExchangeInbox.shared
    @ObservedObject private var undo = UndoToast.shared
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    @State private var showExchangeImport = false

    #if DEBUG
    private static func debugTab() -> MainTab {
        let n = UserDefaults.standard.integer(forKey: "BBDebugTab")
        return n == 3 ? .home : (MainTab(rawValue: n) ?? .home)
    }
    #endif

    private func selectScripted(_ n: Notification) {
        guard let raw = n.object as? Int, let t = MainTab(rawValue: raw) else { return }
        router.tab = t
    }

    private var ground: Color { t.bg }   // `t` is the tab in the function below
    /// One tab: its list, with the account screens (Settings, Activity) it can push, and the page that is open from it.
    private func stack<Root: View, Empty: View>(_ t: MainTab, @ViewBuilder root: @escaping () -> Root, @ViewBuilder empty: @escaping () -> Empty) -> some View {
        BBListDetail(open: router.binding(t), listButton: "Show the list") {
            root()
                .navigationDestination(item: Binding(get: { router.account[t] }, set: { router.account[t] = $0 })) {
                    accountScreen($0).modifier(ListPage(tab: t))
                }
                .modifier(ListPage(tab: t))
        } detail: { page in
            page.make()
                .environment(\.openPage, nil)
                .environment(\.closePage, ClosePageAction { router.close($0, in: t) })
        } empty: {
            Group {
                if let route = router.account[t] { route.empty } else { empty() }
            }
            .background(ground.ignoresSafeArea())
            .environment(\.openPage, OpenPageAction(router: router, tab: t, openId: nil))
        }
        // Open Pass after Turn on sync: an item page of the offline vault, and its Share sheet, go too.
        .id(app.vaultTabRequests)
        .background(ground.ignoresSafeArea())   // an upright iPad leaves the strip of the clock free
    }

    /// The account screens carry the same environment objects as every tab screen (a pushed destination inherits them).
    @ViewBuilder
    private func accountScreen(_ route: AccountRoute) -> some View {
        switch route {
        case .settings: SettingsView()
        case .activity: ActivityView()
        case .export: ExportView()
        }
    }

    /// On an iPad on its side the names of the vaults stand in the sidebar too. A tap on one opens its list in the Vaults tab: the tab that is
    /// selected stays Vaults, so a page that is open there stays the same one when the iPad is turned.
    private var selection: Binding<SideTab> {
        Binding(get: { router.side }, set: { router.choose($0, sidebar: showsPlaces && router.hasSidebar) })
    }
    private var showsPlaces: Bool { width == .side && UIDevice.current.userInterfaceIdiom == .pad }

    private func placeTab(_ place: VaultPlace, _ name: Text, symbol: String, colour: Color, ground: Color, count: Int) -> some TabContent<SideTab> {
        let isShown = router.tab == .vaults && router.account[.vaults] == nil && router.isShown(place)
        return Tab(value: SideTab.place(place)) { t.bg.ignoresSafeArea().onAppear { router.arrived() } } label: {
            Label { isShown ? name.bold() : name } icon: { Image(uiImage: SideIcon.image(symbol, colour: colour, ground: ground, dark: t.dark, isShown: isShown)) }
        }
        .badge(Text(verbatim: "\(count)"))
        .tabPlacement(.sidebarOnly)
    }

    var body: some View {
        TabView(selection: selection) {
            Tab("Home", systemImage: "house", value: SideTab.main(.home)) { stack(.home) { HomeView(router: router, memory: router.memory(.home)) } empty: { NothingOpenView() } }
                .accessibilityIdentifier("tab-home")
            Tab("Vaults", systemImage: "list.bullet.rectangle", value: SideTab.main(.vaults)) { stack(.vaults) { VaultsTabView() } empty: { NothingOpenView() }.vaultDeleteFlow($router.deletingVault) }
                .accessibilityIdentifier("tab-vaults")
            if showsPlaces {
                TabSection("Vaults") {
                    placeTab(.all(type: nil), Text("All items"), symbol: "tray.full", colour: t.text, ground: t.tile, count: index.all.count)
                    placeTab(.all(type: "favorite"), Text("Favorites"), symbol: "star.fill", colour: .yellow, ground: t.tile, count: index.all.filter { $0.item.favorite }.count)
                    ForEach(index.vaults) { v in
                        placeTab(.vault(v), Text(verbatim: v.name), symbol: VaultIcon.of(v).symbol, colour: VaultColor.of(v).fg(t), ground: VaultColor.of(v).tint(t), count: index.count(vault: v.id))
                    }
                }
            }
            Tab("Health", systemImage: "shield", value: SideTab.main(.health)) { stack(.health) { HealthTabView() } empty: { HealthFirstView() } }
                .accessibilityIdentifier("tab-health")
            // No modifier on this Tab: on an iOS 26 device (TestFlight 2064) the search tab sat inside the pill, the iOS 27
            // simulator detached it. The bare `Tab(role: .search)` is Apple's form; the system labels it "Search" itself.
            Tab("Search", systemImage: "magnifyingglass", value: SideTab.main(.search), role: .search) { stack(.search) { SearchView(router: router, memory: router.memory(.search)) } empty: { NothingOpenView() } }
        }
        .tabViewStyle(.sidebarAdaptable)
        .defaultAdaptableTabBarPlacement(showsPlaces ? .sidebar : .tabBar)
        .tabViewSidebarHeader {
            HStack {
                AccountMenuButton(showsVaultFilter: router.tab == .home || router.tab == .search)
                Spacer(minLength: 0)
            }
        }
        .background { PassKeys(router: router) }
        .modifier(ListSheets(router: router))
        // Selecting the round search button activates the search field of the search tab (iOS 26).
        .fullScreenCover(isPresented: $app.goingOffline) { DowngradeFlow(session: app.session) }
        .tabViewSearchActivation(.searchTabSelection)
        .environment(\.selectTab, SelectTabAction { router.tab = $0 })
        .environment(\.appHandle, AppHandle(model: app))
        .environment(\.accountPush, AccountPushAction { router.account[router.tab] = $0 })
        #if DEBUG
        .onAppear { if UserDefaults.standard.integer(forKey: "BBDebugTab") == 3 { router.account[router.tab] = .settings } }
        #endif
        .onChange(of: router.tab) { _, t in Perf.mark("tab.\(t)") }
        .onReceive(NotificationCenter.default.publisher(for: LaunchScript.selectTab)) { selectScripted($0) }   // pass-ios-launch 100: only LaunchScript posts it
        // Behind Settings an open page hears nothing of this.
        .onChange(of: app.vaults.map(\.id)) { _, ids in
            if app.stage == .unlocked { router.drop { $0.vault.map { !ids.contains($0) } ?? false } }
        }
        .onChange(of: index.all.count) {
            if app.stage == .unlocked, index.loaded { router.drop { $0.id.hasPrefix("item:") && index.item(id: String($0.id.dropFirst("item:".count))) == nil } }
        }
        .onChange(of: app.localUnlocked) { _, local in
            guard local else { return }
            router.drop { $0.id.hasPrefix("shared:") }
            // Beside the offline Settings no page of the account stays.
            if width != .narrow { for t in MainTab.allCases where router.opened(t)?.id.hasPrefix("settings:") == true { router.show(nil, in: t) } }
        }
        .onReceive(SharedItems.shared.listed) { ids in
            router.drop { $0.id.hasPrefix("shared:") && !ids.contains(String($0.id.dropFirst("shared:".count))) }
        }
        .onChange(of: app.vaultTabRequests) { _, _ in router.tab = .home; router.close() }   // Settings, and a "needs sync" card on it, go too
        .modifier(AutoLockWatcher())
        .modifier(SyncSheetHost())
        .environmentObject(router)
        // pass-ios-launch 114: the Undo toast covers every tab (a delete from Home or Search pops back to a tab with no toast of its own).
        .overlay(alignment: .bottom) {
            if width != .side, let p = undo.pending {   // on its side at the bottom of the list: `ListPage`
                UndoToastBar(title: p.title) { Task { await app.undoTrash(p) } }.frame(maxWidth: width == .narrow ? nil : 560).transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.default, value: undo.pending)
        // Credential Exchange: another app's export waits in the inbox until the vault is unlocked (this view only exists then).
        .onAppear { if exchange.pending != nil { showExchangeImport = true } }
        .onChange(of: exchange.pending != nil) { _, has in if has { showExchangeImport = true } }
        .sheet(isPresented: $showExchangeImport) {
            NavigationStack {
                ImportView(entry: .settings)
                    .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { showExchangeImport = false } } }
            }
            .toggleStyle(BBSwitchStyle())
            .bbSheetSize()
        }
        .alert("That didn't work", isPresented: Binding(get: { app.actionFailed != nil }, set: { if !$0 { app.actionFailed = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(verbatim: app.actionFailed ?? "") }
        .alert("Move from Apple Passwords", isPresented: Binding(get: { exchange.failure != nil }, set: { if !$0 { exchange.failure = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(exchange.failure ?? "") }
    }
}

/// What every page in the list column gets: what its rows open, and on its side the Undo toast at its bottom.
struct ListPage: ViewModifier {
    let tab: MainTab
    @EnvironmentObject private var router: PassRouter
    @ObservedObject private var undo = UndoToast.shared
    @Environment(\.appHandle) private var handle
    @Environment(\.bbWidth) private var width
    @Environment(\.tabBarPlacement) private var placement
    @State private var own: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .environment(\.openPage, OpenPageAction(router: router, tab: tab, openId: router.opened(tab)?.id))
            .toolbar(removing: .sidebarToggle)   // a pushed list gets the button of the system back when the window turns
            // The list that slides over an upright page is a column, not the full width.
            .environment(\.bbWidth, width == .upright && own > 0 && own < 500 ? .side : width)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { own = $0 }
            .onChange(of: placement == .sidebar, initial: true) { _, has in router.hasSidebar = has }
            .overlay(alignment: .bottom) {
                if width == .side, let p = undo.pending {
                    UndoToastBar(title: p.title) { Task { await handle.model?.undoTrash(p) } }
                        .padding(.bottom, -68)   // the bar keeps clear of a floating tab bar, and here it stands inside one
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.default, value: undo.pending)
    }
}

/// The sheets and questions of the lists, once for all of them.
private struct ListSheets: ViewModifier {
    @ObservedObject var router: PassRouter
    @EnvironmentObject private var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.bbWidth) private var width

    func body(content: Content) -> some View {
        content
            .sheet(item: $router.sheet) { sheet($0) }
            .alert("No new vault now", isPresented: Binding(get: { router.newVaultRefusal != nil }, set: { if !$0 { router.newVaultRefusal = nil } }), presenting: router.newVaultRefusal) { _ in
                Button("OK", role: .cancel) {}.accessibilityIdentifier("new-vault-refused-ok")
            } message: { Text(verbatim: $0) }
    }

    private func letGo(_ row: VaultItem) { if width != .narrow { router.forget("item:\(row.id)") } }

    @ViewBuilder private func sheet(_ s: ListSheet) -> some View {
        switch s {
        case .newItem(let vault, let ground):
            if ground { NewItemFlow(vault: vault).presentationDetents([.medium, .large]).presentationBackground(t.bg).bbSheetSize() }
            else { NewItemFlow(vault: vault).presentationDetents([.medium, .large]).bbSheetSize() }
        case .new(let kind, let vault):
            NavigationStack { NewItemEditor(kind: kind, vault: vault) }
                .environment(\.closeEditor) { router.sheet = nil }
                .paywallAboveSheet()
                .presentationDetents([.large])
                .bbSheetSize()
        case .newVault: VaultEditor(vault: nil).bbSheetSize()
        case .editVault(let v): VaultEditor(vault: v).bbSheetSize()
        // PI-03h: the sheet stops under the title and the "<vault> · n items" line; it can be pulled to full height.
        case .vaults: VaultsSheet().presentationDetents([.fraction(0.86), .large]).bbSheetSize()
        case .move(let row): MoveToVaultSheet(row: row) { letGo(row) }.bbSheetSize()
        case .share(let row, let whole, let shares): ShareSheet(row: row, startWhole: whole).environmentObject(shares).bbSheetSize()
        case .delete(let row):
            DeleteSheet(title: String(localized: "Delete \(row.item.title)?", comment: "Title of the delete sheet; the item's title"),
                        message: TrashCopy.confirm(local: app.localUnlocked),
                        action: String(localized: "Delete item"), id: "confirm-delete-row") {
                router.sheet = nil
                Task {
                    let done = await app.trash(row)
                    if done { letGo(row) }
                    await app.tell(done)
                }
            } cancel: { router.sheet = nil }
            .bbSheetSize()
        }
    }
}

/// The form of a new item without the choice of a kind before it (⌘N).
private struct NewItemEditor: View {
    let kind: NewKind
    let vault: String
    @State private var draft: Draft
    init(kind: NewKind, vault: String) {
        self.kind = kind
        self.vault = vault
        var d = AppModel.newDraft(kind)
        d.vaultId = vault
        _draft = State(initialValue: d)
    }
    var body: some View { ItemEditor(draft: draft) }
}

/// The icon of a name in the sidebar: a vault's in its own colour, and turned around for the one that is open.
@MainActor private enum SideIcon {
    private static var made: [String: UIImage] = [:]

    static func image(_ symbol: String, colour: Color, ground: Color, dark: Bool, isShown: Bool) -> UIImage {
        var e = EnvironmentValues()
        e.colorScheme = dark ? .dark : .light
        let front = UIColor(Color(colour.resolve(in: e))), back = UIColor(Color(ground.resolve(in: e)))
        let key = "\(symbol) \(front) \(back) \(isShown)"
        if let have = made[key] { return have }
        let size = CGSize(width: 28, height: 28)
        let image = UIGraphicsImageRenderer(size: size).image { _ in
            (isShown ? front : back).setFill()
            UIBezierPath(roundedRect: CGRect(origin: .zero, size: size), cornerRadius: 8).fill()
            let glyph = UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold))?
                .withTintColor(isShown ? back : front, renderingMode: .alwaysOriginal)
            if let glyph { glyph.draw(at: CGPoint(x: (size.width - glyph.size.width) / 2, y: (size.height - glyph.size.height) / 2)) }
        }.withRenderingMode(.alwaysOriginal)
        made[key] = image
        return image
    }
}

/// Launch measurement (milliseconds only, nothing else): the process-uptime clock at the Unlock tap, the end of the
/// derivation (the stage turns unlocked) and the first list row. `log show` on the simulator, subsystem io.beebeeb.pass.timing.
enum LaunchTiming {
    nonisolated private static let log = Logger(subsystem: "io.beebeeb.pass.timing", category: "unlock")
    /// `first_row` counts once per unlock: `reset()` at the tap or the match.
    nonisolated(unsafe) private static var rowDone = false
    static func reset() { rowDone = false }
    static func mark(_ key: String) {
        if key == "first_row" { if rowDone { return }; rowDone = true }
        log.notice("t34 \(key, privacy: .public) ms=\(Int(DispatchTime.now().uptimeNanoseconds / 1_000_000), privacy: .public)")
    }
}
