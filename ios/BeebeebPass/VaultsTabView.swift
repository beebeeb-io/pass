import SwiftUI

/// Vaults (P1W-02, pass-ios-design-1pw 05): All items, every vault with its badge and count, and the Types rows, a system List, over `VaultIndex`.
struct VaultsTabView: View {
    @Environment(\.appHandle) private var handle
    private var app: AppModel { handle.model! }
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.theme) private var t
    @State private var creating = false
    @State private var editing: VaultInfo?
    @State private var deleting: VaultInfo?
        /// Vault id -> member count, for the vaults that have other members (shared with me, or mine with a second member).
    @State private var members: [String: Int] = [:]
        @ScaledMetric(relativeTo: .body) private var badge: CGFloat = 52

    /// The type chips, in the design's order; Servers and Passkeys only when the account has any.
    private static let types: [(key: String, title: LocalizedStringResource)] = [
        ("login", "Logins"), ("note", "Notes"), ("card", "Cards"), ("identity", "Identities"),
        ("passkey", "Passkeys"), ("server", "Servers")]

    var body: some View {
        let _ = Perf.body("Vaults", index.all.count)
        List {
            Section {
                NavigationLink { VaultListView(scope: .allVaults(type: nil)) } label: {
                    HStack(spacing: Space.md) {
                        Image(systemName: "tray.full").font(.title3).foregroundStyle(.primary)
                            .frame(width: badge, height: badge)
                            .background(t.tile, in: RoundedRectangle(cornerRadius: badge * 13 / 44, style: .continuous))
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text("All items").font(.body.weight(.semibold))
                            Text("^[\(index.all.count) item](inflect: true)").font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                }
                .accessibilityIdentifier("all-items")
            }
            // Favorites (Guus on 2064): a filtered list here and a token in Search, no longer a Home section.
            Section {
                NavigationLink { VaultListView(scope: .allVaults(type: "favorite")) } label: {
                    HStack(spacing: Space.md) {
                        Image(systemName: "star.fill").foregroundStyle(.yellow).frame(width: 28).accessibilityHidden(true)
                        Text("Favorites")
                        Spacer(minLength: Space.sm)
                        Text(verbatim: "\(index.all.filter { $0.item.favorite }.count)").foregroundStyle(.secondary)
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("vaults-favorites")
            }
            Section("Vaults") {
                ForEach(index.vaults) { v in vaultRow(v) }
                if index.vaults.isEmpty && !index.loaded { SkeletonRows(count: 2) }
                if index.vaults.isEmpty && index.loaded && !index.loading {
                    ContentUnavailableView {
                        Label("No vaults", systemImage: "lock.rectangle.stack")
                    } description: {
                        Text("A vault holds your items. Create one to start.")
                    } actions: {
                        Button { creating = true } label: { Label("New vault", systemImage: "plus").foregroundStyle(.white) }
                            .buttonStyle(.borderedProminent).tint(.blue).accessibilityIdentifier("vaults-empty-new")
                    }
                    .listRowBackground(Color.clear).accessibilityIdentifier("vaults-empty")
                }
            }
            Section("Types") {
                ForEach(typeCounts, id: \.key) { ty in
                    NavigationLink { VaultListView(scope: .allVaults(type: ty.key)) } label: {
                        HStack(spacing: Space.md) {
                            Image(systemName: Self.symbol(ty.key)).foregroundStyle(.secondary).frame(width: 28).accessibilityHidden(true)
                            Text(ty.title)
                            Spacer(minLength: Space.sm)
                            Text(verbatim: "\(ty.count)").foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("type-chip-\(ty.key)")
                }
            }
            Section {
                NavigationLink { TrashView() } label: {
                    HStack(spacing: Space.md) {
                        Image(systemName: "trash").foregroundStyle(.secondary).frame(width: 28).accessibilityHidden(true)
                        Text("Trash")
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("vaults-trash")
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Vaults")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) { AccountMenuButton() }
            ToolbarItem(placement: .primaryAction) {
                Button { creating = true } label: { Label("New vault", systemImage: "plus") }
                    .accessibilityIdentifier("new-vault")
            }
        }
        .refreshable {
            await app.loadVaults()
            await index.refresh(app: app)
        }
        .sheet(isPresented: $creating) { VaultEditor(vault: nil) }
        .sheet(item: $editing) { v in VaultEditor(vault: v) }
        .vaultDeleteFlow($deleting)
        .task(id: index.vaults.map(\.id)) { await loadMembers() }
        .accessibilityIdentifier("vaults-tab")
    }

    private static func symbol(_ key: String) -> String {
        switch key {
        case "login": return "key"
        case "note": return "note.text"
        case "card": return "creditcard"
        case "identity": return "person.crop.rectangle"
        case "passkey": return "person.badge.key"
        default: return "server.rack"
        }
    }

    private func canEdit(_ v: VaultInfo) -> Bool { v.role == nil || v.role == "owner" || v.role == "manager" }

    private func vaultRow(_ v: VaultInfo) -> some View {
        let n = members[v.id] ?? 0
        // Destination links (not values): 2064's value links with a tap gesture opened nothing. The vault becomes the
        // selected one as its list appears, so the list, its search and "New item" work on it.
        return NavigationLink {
            VaultListView(scope: .selectedVault)
                .task {
                    guard app.selected?.id != v.id else { return }
                    app.selected = v
                    await app.loadItems()
                }
        } label: {
            HStack(spacing: Space.md) {
                VaultBadge(vault: v, size: badge)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: v.name).font(.body.weight(.semibold))
                    Text("^[\(index.count(vault: v.id)) item](inflect: true)").font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer(minLength: Space.sm)
                if n > 1 || app.sharedVaultIds.contains(v.id) {
                    Text("Shared · \(max(n, 2))").font(.subheadline).foregroundStyle(.secondary)
                }
            }
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            // Explicit tints: the app tint is the text colour, which drew a blank white circle (2064).
            // The first action sits at the trailing edge: Delete (or Leave), then Edit.
            // No `role: .destructive`: that role removes the row at once, before the dialog; the list then no longer
            // matches the data and UICollectionView aborts on the next reload (invalid number of items, rc4 leg D).
            switch VaultDeletion.block(v, in: index.vaults) {
            case nil: Button("Delete", systemImage: "trash") { deleting = v }.tint(.red)
            case .shared?: Button("Leave", systemImage: "rectangle.portrait.and.arrow.right") { deleting = v }.tint(.red)
            case .lastVault?: EmptyView()
            }
            if canEdit(v) { Button("Edit", systemImage: "pencil") { editing = v }.tint(.blue) }
        }
        .contextMenu {
            if canEdit(v) { Button("Edit Vault", systemImage: "pencil") { editing = v } }
            switch VaultDeletion.block(v, in: index.vaults) {
            case nil: Button("Delete Vault…", systemImage: "trash", role: .destructive) { deleting = v }
            case .shared?: Button("Leave Vault…", systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) { deleting = v }
            case .lastVault?:
                // Shown, but off: the menu says why there is no delete here.
                Button("Delete Vault…", systemImage: "trash", role: .destructive) {}.disabled(true)
                Text("Your only vault can't be deleted")
            }
        }
        .accessibilityIdentifier("vault-row-\(v.name)")
    }

    private var typeCounts: [(key: String, title: LocalizedStringResource, count: Int)] {
        let by = index.typeCounts(.all)
        return Self.types.compactMap { ty in
            let c = by[ty.key] ?? 0
            if (ty.key == "passkey" || ty.key == "server") && c == 0 { return nil }
            return (ty.key, ty.title, c)
        }
    }

    // MARK: members

    private func loadMembers() async {
        guard !app.localUnlocked else { members = [:]; return }
        let s = app.session, ids = index.vaults.map(\.id)
        members = await Task.detached {
            var out: [String: Int] = [:]
            for id in ids {
                let c = (try? s.members(vaultId: id)).flatMap { try? Decode.members($0) }?.count ?? 0
                if c > 1 { out[id] = c }
            }
            return out
        }.value
    }
}
