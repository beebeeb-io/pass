import SwiftUI
import os

/// While an unlock runs (password, Face ID, link), `MainTabs` is built behind the lock screen, empty, invisible, out of reach
/// of taps and VoiceOver, so the first frame after the derivation is not the cost of building it. It holds no item: `items`
/// is empty until the unlock ends, and a failed unlock or a lock drops the built tabs (App.swift).
@MainActor
final class PrebuiltTabs: ObservableObject {
    @Published var building = false
}

/// Root of the unlocked app: three tabs (Home, Vaults, Health), one NavigationStack each, and the floating bar on each tab's
/// root screen only. The system tab bar is hidden; a pushed screen (item, list, Settings) has no bar.
struct MainTabs: View {
    #if DEBUG
    @State private var tab = MainTab(rawValue: min(UserDefaults.standard.integer(forKey: "BBDebugTab"), 2)) ?? .home   // po-i13: BBDebugTab 3 opens Settings without a tap
    #else
    @State private var tab = MainTab.home
    #endif
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var exchange = CredentialExchangeInbox.shared
    @State private var showExchangeImport = false
    @State private var showSearch = false
    @State private var paths: [MainTab: NavigationPath] = [:]

    private func path(_ t: MainTab) -> Binding<NavigationPath> {
        Binding(get: { paths[t] ?? NavigationPath() }, set: { paths[t] = $0 })
    }

    /// One tab: its own stack, the bar under its root screen only (a pushed screen is not the root, so it has none).
    private func stack<Root: View>(_ t: MainTab, @ViewBuilder root: () -> Root) -> some View {
        NavigationStack(path: path(t)) {
            root()
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    FloatingTabBar(selection: $tab) { showSearch = true }.padding(.bottom, Space.sm)
                }
                .navigationDestination(for: AccountRoute.self) { route in
                    switch route {
                    case .settings: SettingsView()
                    case .activity: ActivityView()
                    }
                }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
    }

    /// Pushes on the current tab; from Search, Search closes first.
    private func push(_ route: AccountRoute) {
        let current = tab
        if showSearch {
            showSearch = false
            Task { try? await Task.sleep(for: .milliseconds(400)); paths[current, default: NavigationPath()].append(route) }
        } else {
            paths[current, default: NavigationPath()].append(route)
        }
    }

    var body: some View {
        TabView(selection: $tab) {
            Tab("Home", systemImage: "house", value: MainTab.home) { stack(.home) { HomeView() } }
            Tab("Vaults", systemImage: "list.bullet.rectangle", value: MainTab.vaults) { stack(.vaults) { VaultsTabView() } }
            Tab("Health", systemImage: "shield", value: MainTab.health) { stack(.health) { HealthTabView() } }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
        .environment(\.selectTab, SelectTabAction { tab = $0 })
        .environment(\.accountPush, AccountPushAction { push($0) })
        .fullScreenCover(isPresented: $showSearch) {
            NavigationStack { SearchView() }
                .environment(\.accountPush, AccountPushAction { push($0) })
        }
        #if DEBUG
        .onAppear { if UserDefaults.standard.integer(forKey: "BBDebugTab") == 3 { paths[.home, default: NavigationPath()].append(AccountRoute.settings) } }
        #endif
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
