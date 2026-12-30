import BeebeebWide
import SwiftUI

extension AppModel {
    /// Unlinks an app from a login: a fresh stored copy with `AppLinks.unlinked` applied (every other key kept), saved
    /// with its revision like the favorite toggle; `save` reloads the list and rewrites the QuickType identities.
    @discardableResult func unlinkApp(_ row: VaultItem, appId: String) async -> Bool {
        await focus(vaultOf: row)
        guard var d = await draft(for: row) else { return sayGone() }
        let was = d.raw
        d.raw = AppLinks.unlinked(d.raw, appId: appId)
        guard await save(d, base: was) else { return false }
        await VaultIndex.shared.refresh(app: self)
        return true
    }
}

/// The "Linked apps" section of a login's item view: one row per app (name, App ID in mono) and, in a vault the user can
/// write, an Unlink action. Draws nothing when `apps` is empty.
struct LinkedAppsSection: View {
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    let apps: [LinkedApp]
    let canUnlink: Bool
    let unlink: (LinkedApp) async -> Bool
    @State private var asking: LinkedApp?
    @State private var working = false
    @State private var failed = false

    var body: some View {
        if !apps.isEmpty {
            Section {
                ForEach(apps, id: \.id) { a in
                    HStack(spacing: Space.md) {
                        Image(systemName: "app").foregroundStyle(t.textSecondary).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            if !a.name.isEmpty { Text(a.name).font(.body) }
                            Text(verbatim: a.id).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }.frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("linked-app-\(a.id)")
                        if canUnlink {
                            Button(String(localized: "Unlink", comment: "Item view: remove an app from the login's linked apps")) { asking = a }
                                .font(.subheadline).foregroundStyle(t.redText).buttonStyle(.borderless).disabled(working)
                                .accessibilityIdentifier("unlink-app-\(a.id)")
                        }
                    }
                    .listRowBackground(width == .upright ? t.card : t.field).listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                }
            } header: {
                Text("Linked apps", comment: "Item view: heading of the apps whose sign-in this login fills")
                    .font(.footnote).fontWeight(.regular).foregroundStyle(t.textSecondary).textCase(nil)
            }
            .confirmationDialog(Text("Unlink this app?", comment: "Item view: confirmation title"), isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), titleVisibility: .visible, presenting: asking) { a in
                Button(String(localized: "Unlink", comment: "Item view: remove an app from the login's linked apps"), role: .destructive) {
                    working = true
                    Task { let ok = await unlink(a); working = false; failed = !ok }
                }
            } message: { a in
                Text("Pass stops offering this login in \(a.name.isEmpty ? a.id : a.name). The login itself stays as it is.", comment: "Item view: what unlinking an app does; the app's name")
            }
            .alert(Text("Could not unlink the app.", comment: "Item view: unlink failed"), isPresented: $failed) { Button("OK", role: .cancel) {} }
        }
    }
}
