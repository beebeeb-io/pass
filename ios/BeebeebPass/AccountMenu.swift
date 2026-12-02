import SwiftUI

/// Where the account menu sends the user: a screen pushed on the current tab's stack (from Search, Search closes first).
enum AccountRoute: Hashable { case settings, activity }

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

/// The avatar that opens the account and vault switcher menu (P1W-04): the account row, SHOW (All vaults and each vault,
/// setting `VaultIndex.scope`), New vault..., Activity, Settings, Lock now.
struct AccountMenuButton: View {
    @Environment(\.theme) private var t
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.accountPush) private var push
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 44
    @State private var open = false
    @State private var newVault = false

    /// First letter of the account email; the offline vault has no account, so its initial.
    private var initial: String {
        let s = app.localUnlocked ? (app.selected?.name ?? app.vaults.first?.name ?? "") : app.email
        return s.first.map { String($0).uppercased() } ?? "B"
    }
    private var accountName: String { app.localUnlocked ? String(localized: "Offline vault") : app.email }

    var body: some View {
        Button { open = true } label: {
            Text(initial).font(.headline.bold()).foregroundStyle(t.accentTextOn)
                .frame(width: size, height: size).background(Circle().fill(t.accent))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("account-menu")
        .accessibilityLabel(Text("Account menu"))
        .popover(isPresented: $open, attachmentAnchor: .rect(.bounds), arrowEdge: .top) {
            menu.presentationCompactAdaptation(.popover)
        }
        .sheet(isPresented: $newVault) { VaultEditor(vault: nil) }
    }

    private var menu: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Text(initial).font(.subheadline.bold()).foregroundStyle(t.accentTextOn)
                    .frame(width: 32, height: 32).background(Circle().fill(t.accent))
                Text(accountName).font(.body.weight(.medium)).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 8)
                Image(systemName: "checkmark").foregroundStyle(t.accent).accessibilityHidden(true)
            }
            .padding(.vertical, 10).accessibilityElement(children: .combine)
            Divider().padding(.vertical, 6)
            Text("SHOW").font(.footnote.monospaced()).foregroundStyle(t.textSecondary).padding(.vertical, 6)
            row(Text("All vaults"), id: "menu-scope-all", ticked: index.scope == .all) { index.scope = .all; open = false }
            ForEach(app.vaults) { v in
                row(Text(verbatim: v.name), id: "menu-scope-\(v.name)", note: app.sharedVaultIds.contains(v.id) ? String(localized: "shared") : nil,
                    ticked: index.scope == .vault(v.id)) { index.scope = .vault(v.id); open = false }
            }
            Divider().padding(.vertical, 6)
            row(Text("New vault..."), id: "menu-new-vault") { open = false; later { newVault = true } }
            row(Text("Activity"), id: "menu-activity") { open = false; push(.activity) }
            row(Text("Settings"), id: "menu-settings") { open = false; push(.settings) }
            row(Text("Lock now"), id: "menu-lock") { open = false; app.lock() }
        }
        .padding(.horizontal, 16).padding(.vertical, 8)
        .frame(width: 300).background(t.card)
    }

    private func row(_ title: Text, id: String, note: String? = nil, ticked: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack {
                title.font(.body.weight(.medium)).foregroundStyle(t.text)
                Spacer(minLength: 8)
                if let note { Text(note).font(.footnote.monospaced()).foregroundStyle(t.textSecondary) }
                if ticked { Image(systemName: "checkmark").foregroundStyle(t.accent).accessibilityHidden(true) }
            }
            .frame(minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
        .accessibilityAddTraits(ticked ? .isSelected : [])
    }

    /// A sheet cannot present while the popover is still leaving.
    private func later(_ work: @escaping () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: work)
    }
}
