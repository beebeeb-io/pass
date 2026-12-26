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
struct AccountMenuButton: View {
    @Environment(\.theme) private var t
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.accountPush) private var push
    @Environment(\.self) private var env
    @ScaledMetric(relativeTo: .body) private var scaled: CGFloat = 28
    @State private var newVault = false
    /// Home and Search pass true; Vaults and Health have no use for the filter.
    var showsVaultFilter = false

    @ViewBuilder private func scopeButton(_ scope: VaultScope, name: String, shared: Bool, id: String) -> some View {
        Button { index.scope = scope } label: {
            // In a menu, a second Text is the item's subtitle ("shared" beside a shared vault).
            if index.scope == scope { Label { Text(verbatim: name); if shared { Text("shared") } } icon: { Image(systemName: "checkmark") } }
            else { Text(verbatim: name); if shared { Text("shared") } }
        }.accessibilityIdentifier(id)
    }

    /// Scaled with the text size, capped so the iOS 26 bar never clips it (wave 1 look-back).
    private var size: CGFloat { min(scaled, 32) }

    /// First letter of the account email; the offline vault has no account, so its vault's initial.
    private var initial: String {
        let s = app.localUnlocked ? (app.selected?.name ?? app.vaults.first?.name ?? "") : app.email
        return s.first.map { String($0).uppercased() } ?? "B"
    }
    private var accountName: String { app.localUnlocked ? String(localized: "Offline vault") : app.email }

    var body: some View {
        Menu {
            Section {
                // A ticked button like the scopes below: the app's switch style has no place in a menu.
                Button {} label: { Label { Text(verbatim: accountName) } icon: { Image(systemName: "checkmark") } }
                    .accessibilityIdentifier("menu-account")
            }
            // The vault filter shows only where it applies (Home, Search) and with more than one vault. Plain buttons with a
            // tick rather than a Picker: a Picker whose rows are VStacks did not reliably write the selection back.
            if showsVaultFilter && index.vaults.count > 1 {
                Section("Show") {
                    scopeButton(.all, name: String(localized: "All vaults"), shared: false, id: "menu-scope-all")
                    ForEach(index.vaults) { v in
                        scopeButton(.vault(v.id), name: v.name, shared: app.sharedVaultIds.contains(v.id), id: "menu-scope-\(v.name)")
                    }
                }
            }
            Section {
                if app.mayWrite {
                    Button("New vault...", systemImage: "plus") { newVault = true }.accessibilityIdentifier("menu-new-vault")
                }
                Button("Activity", systemImage: "waveform.path.ecg") { push(.activity) }.accessibilityIdentifier("menu-activity")
                Button("Settings", systemImage: "gearshape") { push(.settings) }.accessibilityIdentifier("menu-settings")
            }
            Section {
                Button("Lock now", systemImage: "lock") { app.lock() }.accessibilityIdentifier("menu-lock")
            }
        } label: {
            // An image label: the iOS 26 bar gives an image item its round glass (square frame), where a custom view
            // label gets a padded capsule (52x36 around a 28 pt disc, wave 4 sim leg).
            if let avatar { Image(uiImage: avatar).renderingMode(.original) } else { disc }
        }
        .accessibilityIdentifier("account-menu")
        .accessibilityLabel(Text("Account menu"))
        .sheet(isPresented: $newVault) { VaultEditor(vault: nil) }
    }

    /// The account initial on an accent disc, `size` square. The colours are resolved here (light or dark), since
    /// ImageRenderer draws outside this view's environment.
    private var disc: some View {
        Text(initial).font(.subheadline.weight(.bold)).lineLimit(1).minimumScaleFactor(0.5)
            .foregroundStyle(Color(t.accentTextOn.resolve(in: env)))
            .frame(width: size, height: size).background(Circle().fill(Color(t.accent.resolve(in: env))))
    }

    /// The disc rendered once per body as an original-colour bitmap, so the bar treats the item as an image.
    private var avatar: UIImage? {
        let r = ImageRenderer(content: disc.environment(\.colorScheme, env.colorScheme))
        r.scale = env.displayScale
        return r.uiImage?.withRenderingMode(.alwaysOriginal)
    }
}
