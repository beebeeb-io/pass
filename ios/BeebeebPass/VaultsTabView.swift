import SwiftUI

/// Vaults (P1W-02, pass-ios-design-1pw 05): All items, every vault with its badge and count, and the TYPES chips, over `VaultIndex`.
struct VaultsTabView: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.theme) private var t
    @State private var creating = false
    @State private var editing: VaultInfo?
    @State private var pushed: Route?
    /// Vault id -> member count, for the vaults that have other members (shared with me, or mine with a second member).
    @State private var members: [String: Int] = [:]
    @ScaledMetric(relativeTo: .body) private var button: CGFloat = 44
    @ScaledMetric(relativeTo: .body) private var badge: CGFloat = 52

    private enum Route: Hashable {
        case allItems
        case vault
        case type(String)
    }

    /// The type chips, in the design's order; Servers and Passkeys only when the account has any.
    private static let types: [(key: String, title: LocalizedStringResource)] = [
        ("login", "Logins"), ("note", "Notes"), ("card", "Cards"), ("identity", "Identities"),
        ("passkey", "Passkeys"), ("server", "Servers")]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                header
                allItemsCard
                Text("Vaults").font(.footnote.monospaced()).textCase(.uppercase).foregroundStyle(t.textSecondary)
                    .padding(.horizontal, Space.sm).accessibilityAddTraits(.isHeader)
                PassCard {
                    ForEach(Array(index.vaults.enumerated()), id: \.element.id) { i, v in
                        if i > 0 { Rectangle().fill(t.cardBorder).frame(height: 1).accessibilityHidden(true) }
                        vaultRow(v)
                    }
                }
                typeChips
            }
            .padding(.horizontal, Space.lg).padding(.bottom, 120)
        }
        .background(t.bg)
        .toolbar(.hidden, for: .navigationBar)
        .refreshable {
            await app.loadVaults()
            await index.refresh(app: app)
        }
        .navigationDestination(item: $pushed) { route in
            switch route {
            case .allItems: VaultListView(scope: .allVaults(type: nil))
            case .vault: VaultListView(scope: .selectedVault)
            case .type(let ty): VaultListView(scope: .allVaults(type: ty))
            }
        }
        .sheet(isPresented: $creating) { VaultEditor(vault: nil).presentationBackground(t.bg) }
        .sheet(item: $editing) { v in VaultEditor(vault: v).presentationBackground(t.bg) }
        .task(id: index.vaults.map(\.id)) { await loadMembers() }
        .accessibilityIdentifier("vaults-tab")
    }

    // MARK: header

    private var header: some View {
        HStack(alignment: .center, spacing: Space.md) {
            Text("Vaults").font(.largeTitle.bold()).foregroundStyle(t.text).accessibilityAddTraits(.isHeader)
            Spacer(minLength: Space.sm)
            Button { creating = true } label: {
                Image(systemName: "plus").font(.title3.weight(.semibold)).foregroundStyle(t.accentTextOn)
                    .frame(width: button, height: button).background(t.accent, in: Circle())
            }
            .accessibilityLabel(Text("New vault")).accessibilityIdentifier("new-vault")
        }
        .padding(.top, Space.sm)
    }

    // MARK: cards

    private var allItemsCard: some View {
        PassCard {
            Button { pushed = .allItems } label: {
                HStack(spacing: Space.md) {
                    Image(systemName: "creditcard").font(.title3).foregroundStyle(t.text)
                        .frame(width: badge, height: badge)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: badge * 13 / 44, style: .continuous))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("All items").font(.body.weight(.semibold)).foregroundStyle(t.text)
                        Text("^[\(index.all.count) item](inflect: true)").font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    chevron
                }
                .padding(.horizontal, 16).padding(.vertical, 14).contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityIdentifier("all-items")
        }
    }

    private var chevron: some View {
        Image(systemName: "chevron.right").font(.body.weight(.semibold)).foregroundStyle(t.textSecondary).accessibilityHidden(true)
    }

    private func canEdit(_ v: VaultInfo) -> Bool { v.role == nil || v.role == "owner" || v.role == "manager" }

    private func vaultRow(_ v: VaultInfo) -> some View {
        let n = members[v.id] ?? 0
        return Button {
            app.selected = v
            Task { await app.loadItems() }
            pushed = .vault
        } label: {
            HStack(spacing: Space.md) {
                VaultBadge(vault: v, size: badge)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: v.name).font(.body.weight(.semibold)).foregroundStyle(t.text)
                    Text("^[\(index.count(vault: v.id)) item](inflect: true)").font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if n > 1 || app.sharedVaultIds.contains(v.id) {
                    Text("Shared · \(max(n, 2))").font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                        .padding(.horizontal, 12).padding(.vertical, 5)
                        .overlay(Capsule().strokeBorder(t.cardBorder, lineWidth: 1))
                } else { chevron }
            }
            .padding(.horizontal, 16).padding(.vertical, 14).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            if canEdit(v) { Button("Edit vault", systemImage: "pencil") { editing = v } }
        }
        .accessibilityIdentifier("vault-row-\(v.name)")
    }

    // MARK: types

    private var typeCounts: [(key: String, title: LocalizedStringResource, count: Int)] {
        let by = index.typeCounts(.all)
        let passkeys = index.all.filter { !$0.item.passkeys.isEmpty }.count
        return Self.types.compactMap { ty in
            let c = ty.key == "passkey" ? passkeys : (by[ty.key] ?? 0)
            if (ty.key == "passkey" || ty.key == "server") && c == 0 { return nil }
            return (ty.key, ty.title, c)
        }
    }

    private var typeChips: some View {
        VStack(alignment: .leading, spacing: Space.sm) {
            Text("Types").font(.footnote.monospaced()).textCase(.uppercase).foregroundStyle(t.textSecondary)
                .padding(.horizontal, Space.sm).accessibilityAddTraits(.isHeader)
            VaultsChipFlow(spacing: Space.sm) {
                ForEach(typeCounts, id: \.key) { ty in
                    Button { pushed = .type(ty.key) } label: {
                        Text("\(Text(ty.title)) \(ty.count)").font(.subheadline.monospaced()).foregroundStyle(t.text)
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .overlay(Capsule().strokeBorder(t.cardBorder, lineWidth: 1))
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain).accessibilityIdentifier("type-chip-\(ty.key)")
                }
            }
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

/// Chips that wrap onto more lines when the row is full (and at accessibility sizes).
private struct VaultsChipFlow: Layout {
    var spacing: CGFloat
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let w = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, maxX: CGFloat = 0
        for s in subviews {
            let z = s.sizeThatFits(.unspecified)
            if x > 0, x + z.width > w { y += row + spacing; x = 0; row = 0 }
            x += z.width + spacing; row = max(row, z.height); maxX = max(maxX, x - spacing)
        }
        return CGSize(width: proposal.width ?? maxX, height: y + row)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, row: CGFloat = 0
        for s in subviews {
            let z = s.sizeThatFits(.unspecified)
            if x > bounds.minX, x + z.width > bounds.maxX { y += row + spacing; x = bounds.minX; row = 0 }
            s.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(z))
            x += z.width + spacing; row = max(row, z.height)
        }
    }
}
