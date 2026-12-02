import SwiftUI
import os

/// While an unlock runs (password, Face ID, link), `MainTabs` is built behind the lock screen, empty, invisible, out of reach
/// of taps and VoiceOver, so the first frame after the derivation is not the cost of building it. It holds no item: `items`
/// is empty until the unlock ends, and a failed unlock or a lock drops the built tabs (App.swift).
@MainActor
final class PrebuiltTabs: ObservableObject {
    @Published var building = false
}

/// Root of the unlocked app: the system tab bar, one NavigationStack per tab.
struct MainTabs: View {
    #if DEBUG
    @State private var tab = UserDefaults.standard.integer(forKey: "BBDebugTab")   // po-i13: opens Settings without a tap
    #else
    @State private var tab = 0
    #endif
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var exchange = CredentialExchangeInbox.shared
    @State private var showExchangeImport = false
    var body: some View {
        TabView(selection: $tab) {
            Tab("Vault", systemImage: "key", value: 0) {
                NavigationStack { VaultListView() }
            }
            .accessibilityIdentifier("tab-vault")
            Tab("Activity", systemImage: "waveform.path.ecg", value: 1) {
                NavigationStack { ActivityView() }
            }
            .accessibilityIdentifier("tab-activity")
            Tab("Settings", systemImage: "gearshape", value: 2) {
                NavigationStack { SettingsView() }
            }
            .accessibilityIdentifier("settings")
        }
        .onChange(of: app.vaultTabRequests) { _, _ in tab = 0 }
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
