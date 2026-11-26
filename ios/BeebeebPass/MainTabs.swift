import SwiftUI

/// Root of the unlocked app: the system tab bar, one NavigationStack per tab.
struct MainTabs: View {
    #if DEBUG
    @State private var tab = UserDefaults.standard.integer(forKey: "BBDebugTab")   // po-i13: opens Settings without a tap
    #else
    @State private var tab = 0
    #endif
    var body: some View {
        TabView(selection: $tab) {
            Tab("Vault", systemImage: "key", value: 0) {
                NavigationStack { VaultListView() }
            }
            .accessibilityIdentifier("tab-vault")
            Tab("Activity", systemImage: "waveform.path.ecg", value: 1) {
                NavigationStack { ActivityView().toolbarVisibility(.hidden, for: .navigationBar) }
            }
            .accessibilityIdentifier("tab-activity")
            Tab("Settings", systemImage: "gearshape", value: 2) {
                NavigationStack { SettingsView().toolbarVisibility(.hidden, for: .navigationBar) }
            }
            .accessibilityIdentifier("settings")
        }
        .modifier(AutoLockWatcher())
    }
}
