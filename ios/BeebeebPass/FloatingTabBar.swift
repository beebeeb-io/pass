import SwiftUI

/// The tabs of the floating bar: Home, Vaults, Health (the round search button sits beside it).
enum MainTab: Int, CaseIterable {
    case home, vaults, health

    var title: LocalizedStringKey {
        switch self { case .home: "Home"; case .vaults: "Vaults"; case .health: "Health" }
    }
    var symbol: String {
        switch self { case .home: "house"; case .vaults: "list.bullet.rectangle"; case .health: "shield" }
    }
    var identifier: String {
        switch self { case .home: "tab-home"; case .vaults: "tab-vaults"; case .health: "tab-health" }
    }
}

/// The floating tab bar plus the round search button (P1W-01..03): a 64 pt pill with Home, Vaults and Health (the selected
/// one in accent) and a separate round 64 pt search button, 16 pt from each side. It replaces the system tab bar; MainTabs
/// puts it on each tab's root screen only.
struct FloatingTabBar: View {
    @Environment(\.theme) private var t
    @Binding var selection: MainTab
    let onSearch: () -> Void
    private let height: CGFloat = 64
    init(selection: Binding<MainTab>, onSearch: @escaping () -> Void) { _selection = selection; self.onSearch = onSearch }

    private var selectedColor: Color { t.dark ? t.accent : t.accentDeep }

    var body: some View {
        HStack(spacing: 10) {
            HStack(spacing: 0) {
                ForEach(MainTab.allCases, id: \.self) { tab in
                    let on = tab == selection
                    Button { selection = tab } label: {
                        VStack(spacing: 3) {
                            Image(systemName: on ? tab.symbol + ".fill" : tab.symbol).font(.title3)
                            Text(tab.title).font(.caption.weight(.medium)).lineLimit(1).minimumScaleFactor(0.6)
                        }
                        .foregroundStyle(on ? selectedColor : t.textSecondary)
                        .frame(maxWidth: .infinity, minHeight: height)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier(tab.identifier)
                    .accessibilityLabel(Text(tab.title))
                    .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
                }
            }
            .padding(.horizontal, 6)
            .background(Capsule().fill(t.card))
            .overlay(Capsule().strokeBorder(t.cardBorder, lineWidth: 1))
            Button(action: onSearch) {
                Image(systemName: "magnifyingglass").font(.title2.weight(.medium)).foregroundStyle(t.text)
                    .frame(width: height, height: height)
                    .background(Circle().fill(t.card))
                    .overlay(Circle().strokeBorder(t.cardBorder, lineWidth: 1))
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("search-button")
            .accessibilityLabel(Text("Search"))
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)   // a bar, not a list: its labels stop growing here, so they fit at Accessibility XL too
        .padding(.horizontal, 16)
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
