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

/// The avatar that opens the account and vault menu: the account row (ticked), a "Show" filter on `VaultIndex.scope`
/// (Home and Search, more than one vault), New vault..., Activity, Settings, Lock now.
/// Every tab root puts it in `ToolbarItem(placement: .topBarLeading)`; the label stays at toolbar size (at most 32 pt).
/// The menu takes a snapshot of these values when it opens: a refresh of the lists behind it does not rebuild it or
/// move it back to its top, and a fixed height cuts the last visible row so it is plain that the menu goes on.
struct AccountMenuButton: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.accountPush) private var push
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.displayScale) private var displayScale
    @EnvironmentObject private var router: PassRouter
    @ScaledMetric(relativeTo: .body) private var scaled: CGFloat = 28
    /// Home and Search pass true; Vaults and Health have no use for the filter.
    var showsVaultFilter = false
    @State private var open = false
    @State private var frozen: AccountMenu.Snapshot?
    /// New vault... was chosen: its sheet opens once the menu is gone, as two presentations at once leave none.
    @State private var wantsVault = false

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

    /// Scaled with the text size, capped so the iOS 26 bar never clips it (wave 1 look-back).
    private var size: CGFloat { min(scaled, 32) }

    private func openMenu() {
        frozen = AccountMenu.Snapshot(initial: initial, accountName: accountName, mayWrite: app.mayWrite, vaults: rows,
                                      scope: index.listedScope, dark: colorScheme == .dark)
        wantsVault = false
        open = true
    }

    private func close() { open = false }

    var body: some View {
        Button { openMenu() } label: {
            // An image label: the iOS 26 bar gives an image item its round glass (square frame), where a custom view
            // label gets a padded capsule (52x36 around a 28 pt disc, wave 4 sim leg).
            if let avatar { Image(uiImage: avatar).renderingMode(.original) } else { disc }
        }
        .accessibilityIdentifier("account-menu")
        .accessibilityLabel(Text("Account menu"))
        // `frozen` is read here, not only inside: else the first opening would still draw without it.
        .popover(isPresented: $open, arrowEdge: .top) { [frozen] in
            if let frozen {
                AccountMenu(snapshot: frozen,
                            pick: { [index] scope in close(); index.scope = scope },
                            newVault: { wantsVault = true; close() },
                            push: AccountPushAction { [push] route in close(); push(route) },
                            lock: { [app] in close(); app.lock() })
                    .equatable()
                    .presentationCompactAdaptation(.popover)
                    .onDisappear {
                        guard wantsVault else { return }
                        wantsVault = false
                        if app.mayWrite { router.sheet = .newVault }
                    }
            }
        }
    }

    /// The account initial on an accent disc, `size` square. The colours are resolved here (light or dark), since
    /// ImageRenderer draws outside this view's environment.
    private var disc: some View {
        // Only the scheme counts for the two colours. The whole environment changes all the time, and the theme in it is
        // made again at every change in AppModel (`Themed` in App.swift), so neither is read here.
        let t = Theme.make(dark: colorScheme == .dark)
        var e = EnvironmentValues()
        e.colorScheme = colorScheme
        return Text(initial).font(.subheadline.weight(.bold)).lineLimit(1).minimumScaleFactor(0.5)
            .foregroundStyle(Color(t.accentTextOn.resolve(in: e)))
            .frame(width: size, height: size).background(Circle().fill(Color(t.accent.resolve(in: e))))
    }

    /// The disc rendered once per body as an original-colour bitmap, so the bar treats the item as an image.
    private var avatar: UIImage? {
        let r = ImageRenderer(content: disc.environment(\.colorScheme, colorScheme))
        r.scale = displayScale
        return r.uiImage?.withRenderingMode(.alwaysOriginal)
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

/// The menu itself: drawn from the snapshot taken when it opened, so a refresh behind it cannot move its scroll
/// position. The view has a fixed height; when the rows are taller, the last visible row is cut by the edge.
private struct AccountMenu: View, Equatable {
    struct Row: Equatable, Identifiable { let id, name: String; let shared: Bool }

    struct Snapshot: Equatable {
        let initial: String
        let accountName: String
        let mayWrite: Bool
        /// Empty when the filter is not shown.
        let vaults: [Row]
        let scope: VaultScope
        let dark: Bool
    }

    let snapshot: Snapshot
    // Not compared: only called from actions.
    let pick: (VaultScope) -> Void
    let newVault: () -> Void
    let push: AccountPushAction
    let lock: () -> Void

    @ScaledMetric(relativeTo: .body) private var rowHeight: CGFloat = 44
    @ScaledMetric(relativeTo: .footnote) private var headerHeight: CGFloat = 32

    static func == (a: AccountMenu, b: AccountMenu) -> Bool { a.snapshot == b.snapshot }

    private static let maxHeight: CGFloat = 300

    /// The height the rows need, capped so that a menu that goes on shows a cut row at its bottom edge.
    private var contentHeight: CGFloat {
        var rows = 4 // account, Activity, Settings, Lock now
        var sections = 3 // account, actions, lock
        var headers = 0
        if snapshot.mayWrite { rows += 1 }
        if !snapshot.vaults.isEmpty {
            rows += 1 + snapshot.vaults.count // All vaults and the vaults
            sections += 1
            headers = 1
        }
        return 16 + CGFloat(rows) * rowHeight + CGFloat(headers) * headerHeight + CGFloat(sections)
    }
    private var height: CGFloat {
        guard contentHeight > Self.maxHeight else { return contentHeight }
        // Half a row stands at the edge, so that it is plain that the menu goes on.
        let top = 8 + (snapshot.vaults.isEmpty ? 0 : headerHeight)
        let rows = ((Self.maxHeight - top) / rowHeight - 0.5).rounded(.down) + 0.5
        return top + rows * rowHeight
    }

    private func row(icon: String, title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Image(systemName: icon).frame(width: 20).accessibilityHidden(true)
                Text(verbatim: title).lineLimit(1)
                Spacer(minLength: 0)
            }
            .font(.body)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, minHeight: rowHeight, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
    }

    private func scopeRow(_ target: VaultScope, name: String, shared: Bool, id: String) -> some View {
        Button { pick(target) } label: {
            HStack(spacing: 12) {
                Image(systemName: "checkmark").frame(width: 20).opacity(snapshot.scope == target ? 1 : 0)
                    .accessibilityHidden(true)
                Text(verbatim: name).lineLimit(1)
                if shared { Text("shared").font(.footnote).foregroundStyle(.secondary) }
                Spacer(minLength: 0)
            }
            .font(.body)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, minHeight: rowHeight, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
    }

    private func header(_ title: String) -> some View {
        Text(title)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, minHeight: headerHeight, alignment: .bottomLeading)
            .padding(.horizontal, 16)
    }

    var body: some View {
        ScrollView(.vertical, showsIndicators: true) {
            VStack(alignment: .leading, spacing: 0) {
                // A ticked button like the scopes below.
                row(icon: "checkmark", title: snapshot.accountName, id: "menu-account") {}
                Divider()
                // Plain buttons with a tick rather than a Picker: a Picker whose rows are VStacks did not reliably write the selection back.
                if !snapshot.vaults.isEmpty {
                    header(String(localized: "Show"))
                    scopeRow(.all, name: String(localized: "All vaults"), shared: false, id: "menu-scope-all")
                    ForEach(snapshot.vaults) { v in
                        scopeRow(.vault(v.id), name: v.name, shared: v.shared, id: "menu-scope-\(v.name)")
                    }
                    Divider()
                }
                if snapshot.mayWrite {
                    row(icon: "plus", title: String(localized: "New vault..."), id: "menu-new-vault") { newVault() }
                }
                row(icon: "waveform.path.ecg", title: String(localized: "Activity"), id: "menu-activity") { push(.activity) }
                row(icon: "gearshape", title: String(localized: "Settings"), id: "menu-settings") { push(.settings) }
                Divider()
                row(icon: "lock", title: String(localized: "Lock now"), id: "menu-lock") { lock() }
                Divider()
            }
            .padding(.vertical, 8)
        }
        .scrollIndicatorsFlash(onAppear: true)
        .frame(width: 280, height: height, alignment: .top)
        .clipped()
    }
}
