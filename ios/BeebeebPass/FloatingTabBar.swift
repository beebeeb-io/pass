import SwiftUI

/// The tabs of the floating bar: Home, Vaults, Health (the round search button sits beside it).
enum MainTab: Int, CaseIterable {
    case home, vaults, health
}

/// The floating tab bar plus the round search button (03). A stub until its task fills it.
struct FloatingTabBar: View {
    @Environment(\.theme) private var t
    @Binding var selection: MainTab
    let onSearch: () -> Void
    init(selection: Binding<MainTab>, onSearch: @escaping () -> Void) { _selection = selection; self.onSearch = onSearch }
    var body: some View {
        HStack {
            Picker(selection: $selection) {
                Text("Home").tag(MainTab.home)
                Text("Vaults").tag(MainTab.vaults)
                Text("Health").tag(MainTab.health)
            } label: { Text("Tab") }
            .pickerStyle(.segmented)
            Button(action: onSearch) { Image(systemName: "magnifyingglass") }
                .accessibilityLabel(Text("Search"))
        }
        .padding().background(t.bg)
    }
}

/// Switches the main tab from inside a tab (Home's score row opens Health). MainTabs sets it (03); the default does nothing.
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
