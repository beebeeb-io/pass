import SwiftUI
import os

/// While an unlock runs (password, Face ID, link), `MainTabs` is built behind the lock screen, empty, invisible, out of reach
/// of taps and VoiceOver, so the first frame after the derivation is not the cost of building it. It holds no item: `items`
/// is empty until the unlock ends, and a failed unlock or a lock drops the built tabs (App.swift).
@MainActor
final class PrebuiltTabs: ObservableObject {
    @Published var building = false
    /// True while MainTabs selects the search tab behind the lock screen to build it (pass-ios-launch 97): the search view then
    /// does not raise the keyboard. Plain flag, read from the main actor only.
    nonisolated(unsafe) static var warmingSearch = false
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

/// Root of the unlocked app (NUI-Root): the system `TabView` with Home, Vaults and Health and the search tab, one
/// NavigationStack each with the `AccountRoute` destinations. The system tab bar shows on tab roots and pushed screens.
struct MainTabs: View {
    #if DEBUG
    @State private var tab = MainTabs.debugTab()   // po-i13: BBDebugTab 0-2 a tab, 3 Settings on Home, 4 Search
    #else
    @State private var tab = MainTab.home
    #endif
    @EnvironmentObject private var app: AppModel
    @EnvironmentObject private var prebuilt: PrebuiltTabs
    @State private var warming = false
    @ObservedObject private var exchange = CredentialExchangeInbox.shared
    @State private var showExchangeImport = false
    @State private var paths: [MainTab: NavigationPath] = [:]
    /// The account screen open on each tab (Settings, Activity): an item destination on that tab's own root, not a value
    /// in a NavigationPath. The path form lost its `AccountRoute` destination after Home items and Search had been
    /// browsed (a blank page with a warning triangle, pii-09 sim leg); an item binding resolves in place.
    @State private var accountOpen: [MainTab: AccountRoute] = [:]
    #if DEBUG
    private let legacyPush = UserDefaults.standard.bool(forKey: "BBAccountPushLegacy")   // proof leg: the old path form
    #else
    private let legacyPush = false
    #endif

    #if DEBUG
    private static func debugTab() -> MainTab {
        let n = UserDefaults.standard.integer(forKey: "BBDebugTab")
        return n == 3 ? .home : (MainTab(rawValue: n) ?? .home)
    }
    #endif

    private func path(_ t: MainTab) -> Binding<NavigationPath> {
        Binding(get: { paths[t] ?? NavigationPath() }, set: { paths[t] = $0 })
    }

    /// One tab: its own stack and the account screens (Settings, Activity) it can push.
    @ViewBuilder
    private func stack<Root: View>(_ t: MainTab, @ViewBuilder root: () -> Root) -> some View {
        if legacyPush {
            NavigationStack(path: path(t)) {
                root()
                    .navigationDestination(for: AccountRoute.self) { accountScreen($0) }
            }
        } else {
            NavigationStack {
                root()
                    .navigationDestination(item: Binding(get: { accountOpen[t] }, set: { accountOpen[t] = $0 })) { accountScreen($0) }
            }
        }
    }

    /// The account screens carry the same environment objects as every tab screen (a pushed destination inherits them).
    @ViewBuilder
    private func accountScreen(_ route: AccountRoute) -> some View {
        switch route {
        case .settings: SettingsView()
        case .activity: ActivityView()
        }
    }

    /// Pushes on the current tab's stack (Search included: it is a tab with its own stack).
    private func push(_ route: AccountRoute) {
        if legacyPush { paths[tab, default: NavigationPath()].append(route) } else { accountOpen[tab] = route }
    }

    var body: some View {
        TabView(selection: $tab) {
            Tab("Home", systemImage: "house", value: MainTab.home) { stack(.home) { HomeView() } }
                .accessibilityIdentifier("tab-home")
            Tab("Vaults", systemImage: "list.bullet.rectangle", value: MainTab.vaults) { stack(.vaults) { VaultsTabView() } }
                .accessibilityIdentifier("tab-vaults")
            Tab("Health", systemImage: "shield", value: MainTab.health) { stack(.health) { HealthTabView() } }
                .accessibilityIdentifier("tab-health")
            // No modifier on this Tab: on an iOS 26 device (TestFlight 2064) the search tab sat inside the pill, the iOS 27
            // simulator detached it. The bare `Tab(role: .search)` is Apple's form; the system labels it "Search" itself.
            Tab("Search", systemImage: "magnifyingglass", value: MainTab.search, role: .search) { stack(.search) { SearchView() } }
        }
        // Selecting the round search button activates the search field of the search tab (iOS 26).
        .tabViewSearchActivation(warming ? .automatic : .searchTabSelection)
        // pass-ios-launch 97: a tab's content is built when it is first selected, so the search tab's first build (313-387 ms
        // hang at the first tap) is paid here, behind the lock screen, while the derivation runs: select it once, go back.
        .task {
            guard prebuilt.building, tab == .home else { return }
            warming = true; PrebuiltTabs.warmingSearch = true
            tab = .search
            try? await Task.sleep(for: .milliseconds(120))
            if tab == .search { tab = .home }
            try? await Task.sleep(for: .milliseconds(50))
            warming = false; PrebuiltTabs.warmingSearch = false
        }
        .environment(\.selectTab, SelectTabAction { tab = $0 })
        .environment(\.appHandle, AppHandle(model: app))
        .environment(\.accountPush, AccountPushAction { push($0) })
        #if DEBUG
        .onAppear { if UserDefaults.standard.integer(forKey: "BBDebugTab") == 3 { push(.settings) } }
        #endif
        .onChange(of: tab) { _, t in Perf.mark("tab.\(t)") }
        .onChange(of: app.vaultTabRequests) { _, _ in tab = .home }
        .modifier(AutoLockWatcher())
        // Credential Exchange: another app's export waits in the inbox until the vault is unlocked (this view only exists then).
        .onAppear { if exchange.pending != nil { showExchangeImport = true } }
        .onChange(of: exchange.pending != nil) { _, has in if has { showExchangeImport = true } }
        .sheet(isPresented: $showExchangeImport) {
            NavigationStack {
                ImportView(entry: .settings)
                    .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { showExchangeImport = false } } }
            }
        }
        .alert("Move from Apple Passwords", isPresented: Binding(get: { exchange.failure != nil }, set: { if !$0 { exchange.failure = nil } })) {
            Button("OK", role: .cancel) {}
        } message: { Text(exchange.failure ?? "") }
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
