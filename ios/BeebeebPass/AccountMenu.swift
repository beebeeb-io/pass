import BeebeebWide
import SwiftUI

/// Where the account menu sends the user: a screen pushed on the current tab's stack (Search is a tab with its own stack).
enum AccountRoute: Hashable { case settings, activity, export }

/// Set by MainTabs: pushes an `AccountRoute` on the current tab. The default does nothing.
struct AccountPushAction {
    let action: @MainActor (AccountRoute) -> Void
    init(_ action: @escaping @MainActor (AccountRoute) -> Void = { _ in }) { self.action = action }
    @MainActor func callAsFunction(_ route: AccountRoute) { action(route) }
}

private struct AccountPushKey: EnvironmentKey { static let defaultValue = AccountPushAction() }
extension EnvironmentValues {
    var accountPush: AccountPushAction {
        get { self[AccountPushKey.self] }
        set { self[AccountPushKey.self] = newValue }
    }
}

/// The avatar that opens the account and vault menu (P1W-04's content in a system `Menu`): the account row (ticked), a
/// "Show" filter on `VaultIndex.scope` (Home and Search, more than one vault), New vault..., Activity, Settings, Lock now.
/// Every tab root puts it in `ToolbarItem(placement: .topBarLeading)`; the label stays at toolbar size (at most 32 pt).
/// This part follows the models and works out plain values; `AccountMenu` draws again only when one of those changes.
struct AccountMenuButton: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.accountPush) private var push
    @Environment(\.colorScheme) private var colorScheme
    @EnvironmentObject private var router: PassRouter
    /// Home and Search pass true; Vaults and Health have no use for the filter.
    var showsVaultFilter = false

    /// First letter of the account email; the offline vault has no account, so its vault's initial.
    private var initial: String {
        let s = app.localUnlocked ? (app.selected?.name ?? app.vaults.first?.name ?? "") : app.email
        return s.first.map { String($0).uppercased() } ?? "B"
    }
    private var accountName: String { app.localUnlocked ? String(localized: "Offline vault") : app.email }
    /// The vault filter shows only where it applies (Home, Search) and with more than one vault.
    private var rows: [AccountMenu.Row] {
        guard showsVaultFilter && index.vaults.count > 1 else { return [] }
        return index.vaults.map { AccountMenu.Row(id: $0.id, name: $0.name, shared: app.sharedVaultIds.contains($0.id)) }
    }

    var body: some View {
        AccountMenu(initial: initial, accountName: accountName, mayWrite: app.mayWrite, vaults: rows, scope: index.listedScope,
                    dark: colorScheme == .dark,
                    pick: { [index] in index.scope = $0 }, newVault: { [router] in router.sheet = .newVault }, push: push, lock: { [app] in app.lock() })
            .equatable()
    }
}

/// The account button in the bar of a tab. The sidebar has it on top, so the lists beside an open sidebar have none.
struct AccountItem: ToolbarContent {
    @Environment(\.tabBarPlacement) private var placement
    var showsVaultFilter = false

    var body: some ToolbarContent {
        if placement != .sidebar {
            ToolbarItem(placement: .topBarLeading) { AccountMenuButton(showsVaultFilter: showsVaultFilter) }
        }
    }
}

extension AccountRoute {
    /// Beside an account page from which nothing is open: its own name, and nothing of the tab under it.
    @ViewBuilder var empty: some View {
        switch self {
        case .settings: ContentUnavailableView("Settings", systemImage: "gearshape")
        case .activity: ContentUnavailableView("Activity", systemImage: "waveform.path.ecg")
        case .export: ContentUnavailableView("Export", systemImage: "square.and.arrow.up")
        }
    }
}

/// The menu itself: inputs by value, so an open menu is not built again (and thrown back to its top) by a change it does not show.
private struct AccountMenu: View, Equatable {
    struct Row: Equatable, Identifiable { let id, name: String; let shared: Bool }

    let initial: String
    let accountName: String
    let mayWrite: Bool
    /// Empty when the filter is not shown.
    let vaults: [Row]
    let scope: VaultScope
    let dark: Bool
    // Not compared: only called from actions.
    let pick: (VaultScope) -> Void
    let newVault: () -> Void
    let push: AccountPushAction
    let lock: () -> Void

    @Environment(\.colorScheme) private var scheme
    @Environment(\.displayScale) private var displayScale
    @ScaledMetric(relativeTo: .body) private var scaled: CGFloat = 28

    static func == (a: AccountMenu, b: AccountMenu) -> Bool {
        a.initial == b.initial && a.accountName == b.accountName && a.mayWrite == b.mayWrite && a.vaults == b.vaults
            && a.scope == b.scope && a.dark == b.dark
    }

    @ViewBuilder private func scopeButton(_ target: VaultScope, name: String, shared: Bool, id: String) -> some View {
        Button { pick(target) } label: {
            // In a menu, a second Text is the item's subtitle ("shared" beside a shared vault).
            if scope == target { Label { Text(verbatim: name); if shared { Text("shared") } } icon: { Image(systemName: "checkmark") } }
            else { Text(verbatim: name); if shared { Text("shared") } }
        }.accessibilityIdentifier(id)
    }

    /// Scaled with the text size, capped so the iOS 26 bar never clips it (wave 1 look-back).
    private var size: CGFloat { min(scaled, 32) }

    var body: some View {
        Menu {
            Section {
                // A ticked button like the scopes below: the app's switch style has no place in a menu.
                Button {} label: { Label { Text(verbatim: accountName) } icon: { Image(systemName: "checkmark") } }
                    .accessibilityIdentifier("menu-account")
            }
            // Plain buttons with a tick rather than a Picker: a Picker whose rows are VStacks did not reliably write the selection back.
            if !vaults.isEmpty {
                Section("Show") {
                    scopeButton(.all, name: String(localized: "All vaults"), shared: false, id: "menu-scope-all")
                    ForEach(vaults) { v in
                        scopeButton(.vault(v.id), name: v.name, shared: v.shared, id: "menu-scope-\(v.name)")
                    }
                }
            }
            Section {
                if mayWrite {
                    Button("New vault...", systemImage: "plus") { newVault() }.accessibilityIdentifier("menu-new-vault")
                }
                Button("Activity", systemImage: "waveform.path.ecg") { push(.activity) }.accessibilityIdentifier("menu-activity")
                Button("Settings", systemImage: "gearshape") { push(.settings) }.accessibilityIdentifier("menu-settings")
            }
            Section {
                Button("Lock now", systemImage: "lock") { lock() }.accessibilityIdentifier("menu-lock")
            }
        } label: {
            // An image label: the iOS 26 bar gives an image item its round glass (square frame), where a custom view
            // label gets a padded capsule (52x36 around a 28 pt disc, wave 4 sim leg).
            if let avatar { Image(uiImage: avatar).renderingMode(.original) } else { disc }
        }
        .accessibilityIdentifier("account-menu")
        .accessibilityLabel(Text("Account menu"))
    }

    /// The account initial on an accent disc, `size` square. The colours are resolved here (light or dark), since
    /// ImageRenderer draws outside this view's environment.
    private var disc: some View {
        // Only the scheme counts for the two colours. The whole environment changes all the time, and the theme in it is
        // made again at every change in AppModel (`Themed` in App.swift), so neither is read here.
        let t = Theme.make(dark: dark)
        var e = EnvironmentValues()
        e.colorScheme = scheme
        return Text(initial).font(.subheadline.weight(.bold)).lineLimit(1).minimumScaleFactor(0.5)
            .foregroundStyle(Color(t.accentTextOn.resolve(in: e)))
            .frame(width: size, height: size).background(Circle().fill(Color(t.accent.resolve(in: e))))
    }

    /// The disc rendered once per body as an original-colour bitmap, so the bar treats the item as an image.
    private var avatar: UIImage? {
        let r = ImageRenderer(content: disc.environment(\.colorScheme, scheme))
        r.scale = displayScale
        return r.uiImage?.withRenderingMode(.alwaysOriginal)
    }
}
