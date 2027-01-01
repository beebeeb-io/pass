import BeebeebWide
import SwiftUI

extension PassSession {
    /// Whether travel mode is on; nil when it could not be learned. Asks the server: call it off the main actor. An offline
    /// vault, and a server without the settings route (404), have no travel mode.
    func travelIsOn() -> Bool? {
        if isLocal() { return false }
        do { return try travelState() } catch { return "\(error)".contains("404") ? false : nil }
    }

    /// Why no vault may be made now, nil when one may: travel mode hides every vault that is not marked safe, so a new one
    /// would be gone from the list at once.
    func newVaultRefusal() -> String? {
        switch travelIsOn() {
        case false?: return nil
        case true?: return String(localized: "Travel mode is on and hides new vaults. Turn travel mode off first, then create the vault.")
        case nil: return String(localized: "Could not check if travel mode is on, so no vault was created. Try again.")
        }
    }
}

/// In place of an empty list when there is no vault at all: `content` only when travel mode is known to be off, else that it hides
/// the vaults, or that it could not be checked.
struct NoVaultsView<Content: View>: View {
    private enum Found { case checking, off, on, unknown }
    let app: AppModel
    @ViewBuilder let content: () -> Content
    @State private var found = Found.checking
    @State private var settings = false

    var body: some View {
        switch found {
        case .checking: ProgressView().frame(maxWidth: .infinity).task { await check() }
        case .off: content()
        case .on:
            ContentUnavailableView {
                Label("Travel mode is on", systemImage: "airplane")
            } description: {
                Text("It hides your vaults until you turn it off. They aren't deleted.")
            } actions: {
                Button("Turn travel mode off") { settings = true }.buttonStyle(.main(wide: false)).accessibilityIdentifier("no-vaults-travel")
            }
            .bbSheet(isPresented: $settings, onDismiss: again) {
                NavigationStack {
                    TravelView().toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { settings = false } } }
                }.environmentObject(app).toggleStyle(BBSwitchStyle())
                .bbSheetSize()
            }
        case .unknown:
            ContentUnavailableView {
                Label("Could not check your vaults", systemImage: "exclamationmark.triangle")
            } description: {
                Text("Pass found no vaults, and could not check if travel mode hides them. Try again.")
            } actions: {
                Button("Try again", action: again).buttonStyle(.main(wide: false)).accessibilityIdentifier("no-vaults-again")
            }
        }
    }

    private func check() async {
        let s = app.session
        let on = await Task.detached { s.travelIsOn() }.value
        guard !Task.isCancelled else { return }
        found = on == true ? .on : on == false ? .off : .unknown
    }

    /// The list is read again first: the vaults may be back.
    private func again() {
        Task {
            await app.loadVaults()
            await VaultIndex.shared.refresh(app: app)
            found = .checking
        }
    }
}

/// In place of the items of one vault that is not in the list any more: says that travel mode hides it, that it was deleted or is
/// no longer shared, or that it could not be checked.
struct GoneVaultView: View {
    private enum Found { case checking, off, on, unknown }
    let app: AppModel
    @State private var found = Found.checking
    @State private var settings = false

    var body: some View {
        switch found {
        case .checking: ProgressView().frame(maxWidth: .infinity).task { await check() }
        case .on:
            ContentUnavailableView {
                Label("Travel mode hides this vault", systemImage: "airplane")
            } description: {
                Text("It isn't deleted. It comes back when you turn travel mode off.")
            } actions: {
                Button("Turn travel mode off") { settings = true }.buttonStyle(.main(wide: false)).accessibilityIdentifier("gone-vault-travel")
            }
            .bbSheet(isPresented: $settings, onDismiss: again) {
                NavigationStack {
                    TravelView().toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { settings = false } } }
                }.environmentObject(app).toggleStyle(BBSwitchStyle())
                .bbSheetSize()
            }
        case .off:
            ContentUnavailableView("This vault isn't here any more", systemImage: "lock.slash",
                                   description: app.localUnlocked ? Text("Vaults shared with you are not in your offline vault.")
                                       : Text("It was deleted, or it is no longer shared with you."))
                .accessibilityIdentifier("gone-vault")
        case .unknown:
            ContentUnavailableView {
                Label("This vault isn't on this \(BBDevice.word) now", systemImage: "exclamationmark.triangle")
            } description: {
                Text("Pass could not check if travel mode hides it. Try again.")
            } actions: {
                Button("Try again", action: again).buttonStyle(.main(wide: false)).accessibilityIdentifier("gone-vault-again")
            }
        }
    }

    private func check() async {
        let s = app.session
        let on = await Task.detached { s.travelIsOn() }.value
        guard !Task.isCancelled else { return }
        found = on == true ? .on : on == false ? .off : .unknown
    }

    /// The list is read again first: the vault may be back, and then the page shows it.
    private func again() {
        Task {
            await app.loadVaults()
            await VaultIndex.shared.refresh(app: app)
            found = .checking
        }
    }
}

/// Vaults (P1W-02, pass-ios-design-1pw 05): All items, every vault with its badge and count, and the Types rows, a system List, over `VaultIndex`.
struct VaultsTabView: View {
    @Environment(\.appHandle) private var handle
    private var app: AppModel { handle.model! }
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var access = PassAccessStore.shared
    @EnvironmentObject private var router: PassRouter
    @Environment(\.theme) private var t
    /// The travel mode check before "New vault" runs; its answer when no vault may be made.
    @State private var checking = false
    /// The "Shared with me" row under the vaults; its counts and words come from the same model as Shared with me.
    @StateObject private var shares = ShareModel()
        /// Vault id -> member count, for the vaults that have other members (shared with me, or mine with a second member).
    @State private var members: [String: Int] = [:]
        @ScaledMetric(relativeTo: .body) private var badge: CGFloat = 52

    /// The type chips, in the design's order; Servers and Passkeys only when the account has any.
    private static let types: [(key: String, title: LocalizedStringResource)] = [
        ("login", "Logins"), ("note", "Notes"), ("card", "Cards"), ("identity", "Identities"),
        ("passkey", "Passkeys"), ("server", "Servers")]

    var body: some View {
        let _ = Perf.body("Vaults", index.all.count)
        Group {
            if access.noCopy { NoCopyView() }
            else {
        List {
            if app.planLine { Section { PlanLine().listRowInsets(EdgeInsets()).listRowBackground(Color.clear) } }
            Section {
                PlaceRow(place: .all(type: nil)) {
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
                PlaceRow(place: .all(type: "favorite")) {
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
                if index.vaults.isEmpty && index.loaded {   // also while a check runs: the travel mode sheet hangs on this view
                    NoVaultsView(app: app) {
                        ContentUnavailableView {
                            Label("No vaults", systemImage: "lock.rectangle.stack")
                        } description: {
                            if app.mayWrite { Text("A vault holds your items. Create one to start.") }
                        } actions: {
                            if app.mayWrite {
                                Button(action: newVault) { Label("New vault", systemImage: "plus").foregroundStyle(t.accentTextOn) }
                                    .buttonStyle(.main(wide: false)).disabled(checking).accessibilityIdentifier("vaults-empty-new")
                            }
                        }
                    }
                    .listRowBackground(Color.clear).accessibilityIdentifier("vaults-empty")
                }
                if SharedGate.showRow(items: shares.shared.count, vaults: shares.sharedVaults.count) {
                    PlaceRow(place: .shared) {
                        HStack(spacing: Space.md) {
                            Image(systemName: "person.2").font(.title3).foregroundStyle(t.textSecondary)
                                .frame(width: badge, height: badge)
                                .background(t.tile, in: RoundedRectangle(cornerRadius: badge * 13 / 44, style: .continuous))
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Shared with me").font(.body.weight(.semibold))
                                Text(SharedGate.rowSubtitle(items: shares.shared.count, vaults: shares.sharedVaults.count))
                                    .font(.subheadline).foregroundStyle(.secondary)
                            }
                            Spacer(minLength: Space.sm)
                        }
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("shared-with-me-row")
                }
            }
            Section("Types") {
                ForEach(typeCounts, id: \.key) { ty in
                    PlaceRow(place: .all(type: ty.key)) {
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
                PlaceRow(place: .trash) {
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
            AccountItem()
            ToolbarItem(placement: .primaryAction) {
                if app.mayWrite {
                    Button(action: newVault) { Label("New vault", systemImage: "plus") }
                        .disabled(checking).accessibilityIdentifier("new-vault")
                }
            }
        }
        .refreshable {
            if app.syncStopped { await app.askPlan() }
            else {
                await app.loadVaults()
                await index.refresh(app: app)
                if app.stage == .unlocked { await shares.refresh(app: app, vault: nil) }
            }
        }
        // Settings stands in the same column: the place waits under it and is there again when it closes.
        .navigationDestination(item: Binding(get: { router.account[.vaults] == nil ? router.place : nil },
                                             set: { if router.account[.vaults] == nil { router.place = $0 } })) {
            VaultPlaceView(place: $0).environmentObject(shares).modifier(ListPage(tab: .vaults))
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in
            Task { await app.freshen(); if app.stage == .unlocked { await shares.refresh(app: app, vault: nil) } }
        }
        .task(id: index.vaults.map(\.id)) {
            await loadMembers()
            if app.stage == .unlocked { await shares.refresh(app: app, vault: nil) }
        }
        .accessibilityIdentifier("vaults-tab")
            }
        }
    }

    private func newVault() {
        guard !checking else { return }
        checking = true
        let s = app.session
        Task {
            let no = await Task.detached { s.newVaultRefusal() }.value
            checking = false
            guard app.session === s else { return }
            if let no { router.newVaultRefusal = no } else { router.sheet = .newVault }
        }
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
        return PlaceRow(place: .vault(v)) {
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
            case nil: if app.mayWrite { Button("Delete", systemImage: "trash") { router.deletingVault = v }.tint(.red) }
            case .shared?: Button("Leave", systemImage: "rectangle.portrait.and.arrow.right") { router.deletingVault = v }.tint(.red)
            case .lastVault?: EmptyView()
            }
            if canEdit(v) && app.mayWrite { Button("Edit", systemImage: "pencil") { router.sheet = .editVault(v) }.tint(.blue) }
        }
        .contextMenu {
            if canEdit(v) && app.mayWrite { Button("Edit Vault", systemImage: "pencil") { router.sheet = .editVault(v) } }
            switch VaultDeletion.block(v, in: index.vaults) {
            case nil: if app.mayWrite { Button("Delete Vault…", systemImage: "trash", role: .destructive) { router.deletingVault = v } }
            case .shared?: Button("Leave Vault…", systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) { router.deletingVault = v }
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

/// The list behind a row of the Vaults tab, or behind a name in the sidebar.
struct VaultPlaceView: View {
    @EnvironmentObject private var app: AppModel
    @EnvironmentObject private var router: PassRouter
    @Environment(\.bbWidth) private var width
    let place: VaultPlace

    var body: some View {
        switch place {
        case .all(let type): VaultListView(scope: .allVaults(type: type), memory: router.memory(.place(place))).id(place)
        case .trash: TrashView()
        case .shared: SharedWithMeView()   // the model of the Vaults tab: its row and this page say the same
        case .vault(let v):
            // The vault becomes the selected one as its list appears, so the list, its search and "New item" work on it.
            VaultListView(scope: .selectedVault, opened: v, memory: router.memory(.place(place)))
                .task {
                    let id = width == .narrow ? v.id : router.picked ?? v.id
                    // Back on this page after the vault went (left, or hidden by travel mode): it is not opened again.
                    guard let now = app.vaults.first(where: { $0.id == id }) else { return }
                    app.pickedVaultId = id
                    guard app.selected?.id != id else { return }
                    app.selected = width == .narrow ? v : now
                    await app.loadItems()
                }
                .id(v.id)
        }
    }
}

/// A row that goes to a list in the same column.
private struct PlaceRow<Label: View>: View {
    @EnvironmentObject private var router: PassRouter
    @Environment(\.bbWidth) private var width
    @Environment(\.theme) private var t
    let place: VaultPlace
    @ViewBuilder let label: () -> Label

    var body: some View {
        Button { router.place = place } label: {
            HStack(spacing: Space.sm) {
                label().frame(maxWidth: .infinity, alignment: .leading)
                if width != .side { RowChevron() }
            }
            .padding(.vertical, width == .upright ? 5 : 0)
            .contentShape(Rectangle())
        }
        .foregroundStyle(.primary).tint(t.text)
        .hoverEffect(.highlight)
    }
}
