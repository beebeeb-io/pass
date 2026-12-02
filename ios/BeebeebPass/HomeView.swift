import SwiftUI

/// Home (P1W-01 content, native look: pass-ios-design-1pw 13): the scope's favorites, its newest items and the health
/// score as one inset-grouped system list under the large-title bar, over `VaultIndex`.
struct HomeView: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var health = HealthStore.shared
    @Environment(\.selectTab) private var selectTab
    @StateObject private var shares = ShareModel()
    @State private var adding = false
    @State private var healthStarted = false
    @State private var reported = 0

    private var caption: String {
        if case .vault(let id) = index.scope, let v = index.vaults.first(where: { $0.id == id }) { return v.name }
        return String(localized: "All vaults")
    }
    private var empty: Bool { index.all.isEmpty && !index.loading && !app.busy }

    var body: some View {
        let favorites = index.favorites, recent = index.recentlyAdded(limit: 3)
        Group {
            if empty {
                ContentUnavailableView {
                    Label("Nothing here yet", systemImage: "key")
                } description: {
                    Text("Add your first item, or import your passwords in the Pass app on your Mac. Everything is encrypted on this iPhone before it syncs.")
                } actions: {
                    Button { addItem() } label: { Text("Add an item") }
                        .buttonStyle(.borderedProminent).accessibilityIdentifier("home-empty-add")
                }
                .accessibilityIdentifier("home-empty")
            } else {
                List {
                    if !favorites.isEmpty {
                        Section {
                            ForEach(favorites) { row in favoriteRow(row) }
                        } header: { Label("Favorites", systemImage: "star.fill") }
                    }
                    if !recent.isEmpty {
                        Section {
                            ForEach(recent) { row in recentRow(row) }
                        } header: { Label("Recently added", systemImage: "clock") }
                    }
                    if !index.all.isEmpty { Section { healthRow } }
                }
                .listStyle(.insetGrouped)
                .accessibilityIdentifier("home")
            }
        }
        .navigationTitle("Home")
        .toolbar {
            ToolbarItem(placement: .largeSubtitle) {
                Text(verbatim: caption).foregroundStyle(.secondary).accessibilityIdentifier("home-scope")
            }
            ToolbarItem(placement: .topBarLeading) { AccountMenuButton() }
            ToolbarItem(placement: .primaryAction) {
                Button { addItem() } label: { Label("Add item", systemImage: "plus") }
                    .accessibilityIdentifier("add-item-home")
            }
        }
        .sheet(isPresented: $adding) { NewItemFlow().presentationDetents([.medium, .large]) }
        .task {
            // One report per unlock when none is held; not on every appearance.
            guard !healthStarted, health.summary == nil, VaultIndex.canRefresh(stage: app.stage) else { return }
            healthStarted = true
            reported = index.all.count
            await health.refresh(app: app)
        }
        // The report was made over fewer items (the first pull ends after Home appears, or an item was added): once more.
        .onChange(of: index.all.count) { _, n in
            guard healthStarted, n != reported else { return }
            reported = n
            Task { await health.refresh(app: app) }
        }
    }

    /// With one vault in scope that vault becomes the selected one first, so the new item lands there.
    private func addItem() {
        if case .vault(let id) = index.scope, app.selected?.id != id, let v = index.vaults.first(where: { $0.id == id }) {
            app.selected = v
            Task { await app.loadItems() }
        }
        adding = true
    }

    // MARK: rows

    private func favoriteRow(_ row: VaultItem) -> some View {
        let secret = Self.copyValue(row)
        return NavigationLink { FocusedItemView(row: row).environmentObject(shares) } label: {
            HStack(spacing: Space.md) {
                rowLabel(row, trailing: nil)
                if let secret {
                    Button { Self.copy(secret.value) } label: { Image(systemName: "doc.on.doc").foregroundStyle(.secondary) }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(secret.password ? Text("Copy password for \(row.item.title)") : Text("Copy username for \(row.item.title)"))
                        .accessibilityIdentifier("home-copy-\(row.item.title)")
                }
            }
        }
        .accessibilityIdentifier("home-fav-\(row.item.title)")
        .swipeActions(edge: .leading) {
            if let secret {
                Button { Self.copy(secret.value) } label: { Label(secret.password ? "Copy password" : "Copy username", systemImage: "doc.on.doc") }
                    .tint(.accentColor)
            }
        }
        .contextMenu { menu(row) }
    }

    private func recentRow(_ row: VaultItem) -> some View {
        NavigationLink { FocusedItemView(row: row).environmentObject(shares) } label: {
            rowLabel(row, trailing: Self.when(row.item.created))
        }
        .accessibilityIdentifier("home-recent-\(row.item.title)")
        .contextMenu { menu(row) }
    }

    @ViewBuilder private func menu(_ row: VaultItem) -> some View {
        if let u = row.item.username, !u.isEmpty { Button("Copy username", systemImage: "person") { Self.copy(u) } }
        if let p = row.item.password, !p.isEmpty { Button("Copy password", systemImage: "key") { Self.copy(p) } }
        Button(row.item.favorite ? "Remove from favorites" : "Add to favorites", systemImage: row.item.favorite ? "star.slash" : "star") {
            Task { _ = await app.setFavorite(row, on: !row.item.favorite) }
        }
    }

    private func rowLabel(_ row: VaultItem, trailing: String?) -> some View {
        HStack(spacing: Space.md) {
            ItemMonogram(row: row)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: row.item.title)
                Text(verbatim: row.subtitle).font(.subheadline).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let trailing { Text(verbatim: trailing).font(.subheadline).foregroundStyle(.secondary) }
        }
    }

    /// The password of a login, else the username; nil when the item has neither.
    static func copyValue(_ row: VaultItem) -> (value: String, password: Bool)? {
        if row.item.type == "login", let p = row.item.password, !p.isEmpty { return (p, true) }
        if let u = row.item.username, !u.isEmpty { return (u, false) }
        return nil
    }

    /// 60 s, this device only, as the vault list's copy.
    private static func copy(_ s: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: s]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
    }

    /// "Today", "Yesterday" or a short date. `created` is in milliseconds.
    static func when(_ created: Int64, now: Date = Date(), calendar: Calendar = .current) -> String {
        let d = Date(timeIntervalSince1970: Double(created) / 1000)
        if calendar.isDate(d, inSameDayAs: now) { return String(localized: "Today") }
        if calendar.isDate(d, inSameDayAs: calendar.date(byAdding: .day, value: -1, to: now) ?? now) { return String(localized: "Yesterday") }
        return d.formatted(.dateTime.day().month(.abbreviated))
    }

    // MARK: health

    @ViewBuilder private var healthRow: some View {
        let s = health.summary
        let logins = index.all.filter { $0.item.type == "login" }.count
        let score = s.map { HealthScore.score($0, logins: logins) }
        Button { selectTab(.health) } label: {
            HStack(spacing: Space.md) {
                Gauge(value: Double(score ?? 0), in: 0...100) {
                    Text("Health score")
                } currentValueLabel: {
                    Text(verbatim: score.map(String.init) ?? "–")
                }
                .gaugeStyle(.accessoryCircularCapacity).tint(.green).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Health score")
                    if let s { Text(verbatim: Self.issues(s)).font(.subheadline).foregroundStyle(.secondary) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary).accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("Health score"))
        .accessibilityValue(Text(verbatim: [score.map { "\($0)" }, s.map(Self.issues)].compactMap { $0 }.joined(separator: ", ")))
        .accessibilityIdentifier("home-health")
    }

    /// The non-zero parts of "n weak, n reused, n breached"; "No issues" when all are 0.
    static func issues(_ s: HealthSummary) -> String {
        let parts = [(s.count("weak"), "weak"), (s.count("reused"), "reused"), (s.count("breached"), "breached")].filter { $0.0 > 0 }
        if parts.isEmpty { return String(localized: "No issues") }
        return parts.map { "\($0.0) \($0.1)" }.joined(separator: ", ")
    }
}
