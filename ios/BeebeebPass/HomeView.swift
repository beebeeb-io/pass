import SwiftUI

/// Home (P1W-01, pass-ios-design-1pw 04): the scope's favorites, its newest items and the health score, over `VaultIndex`.
struct HomeView: View {
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var health = HealthStore.shared
    @Environment(\.theme) private var t
    @Environment(\.selectTab) private var selectTab
    @StateObject private var shares = ShareModel()
    @State private var adding = false
    @State private var opened: VaultItem?
    @State private var healthStarted = false
    @State private var reported = 0
    @ScaledMetric(relativeTo: .body) private var button: CGFloat = 44

    private var caption: String {
        if case .vault(let id) = index.scope, let v = index.vaults.first(where: { $0.id == id }) { return v.name }
        return String(localized: "All vaults")
    }
    private var empty: Bool { index.all.isEmpty && !index.loading && !app.busy }

    var body: some View {
        let favorites = index.favorites, recent = index.recentlyAdded(limit: 3)
        ScrollView {
            VStack(spacing: Space.lg) {
                header
                if empty {
                    HomeEmpty { addItem() }
                } else {
                    if !favorites.isEmpty {
                        PassCard("Favorites", systemImage: "star.fill", iconTint: t.accent) {
                            ForEach(Array(favorites.enumerated()), id: \.element.id) { i, row in
                                if i > 0 { divider }
                                favoriteRow(row)
                            }
                        }
                    }
                    if !recent.isEmpty {
                        PassCard("Recently added", systemImage: "clock", iconTint: Color.blue) {
                            ForEach(Array(recent.enumerated()), id: \.element.id) { i, row in
                                if i > 0 { divider }
                                recentRow(row)
                            }
                        }
                    }
                    if !index.all.isEmpty { healthRow }
                }
            }
            .padding(.horizontal, Space.lg).padding(.bottom, 120)
        }
        .background(t.bg)
        .toolbar(.hidden, for: .navigationBar)
        .navigationDestination(item: $opened) { row in ItemView(row: row).environmentObject(shares) }
        .sheet(isPresented: $adding) { NewItemFlow().presentationDetents([.medium, .large]).presentationBackground(t.bg) }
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
        .accessibilityIdentifier("home")
    }

    private var divider: some View { Rectangle().fill(t.cardBorder).frame(height: 1).accessibilityHidden(true) }

    // MARK: header

    private var header: some View {
        HStack(alignment: .center, spacing: Space.md) {
            AccountMenuButton()
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: caption).font(.caption.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1)
                    .accessibilityIdentifier("home-scope")
                Text("Home").font(.largeTitle.bold()).foregroundStyle(t.text).accessibilityAddTraits(.isHeader)
            }
            Spacer(minLength: Space.sm)
            Button { addItem() } label: {
                Image(systemName: "plus").font(.title3.weight(.semibold)).foregroundStyle(t.accentTextOn)
                    .frame(width: button, height: button).background(t.accent, in: Circle())
            }
            .accessibilityLabel(Text("Add item")).accessibilityIdentifier("add-item-home")
        }
        .padding(.top, Space.sm)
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
        return HStack(spacing: 0) {
            open(row) { rowLabel(row, trailing: nil) }.accessibilityIdentifier("home-fav-\(row.item.title)")
            if let secret {
                Button { Self.copy(secret.value) } label: {
                    Image(systemName: "doc.on.doc").font(.body).foregroundStyle(t.textSecondary)
                        .frame(minWidth: 44, minHeight: 44)
                }
                .padding(.trailing, Space.sm)
                .accessibilityLabel(secret.password ? Text("Copy password for \(row.item.title)") : Text("Copy username for \(row.item.title)"))
                .accessibilityIdentifier("home-copy-\(row.item.title)")
            }
        }
    }

    private func recentRow(_ row: VaultItem) -> some View {
        open(row) { rowLabel(row, trailing: Self.when(row.item.created)) }
            .accessibilityIdentifier("home-recent-\(row.item.title)")
    }

    private func open<L: View>(_ row: VaultItem, @ViewBuilder label: () -> L) -> some View {
        Button {
            Task { await app.focus(vaultOf: row); opened = row }
        } label: { label().contentShape(Rectangle()) }
        .buttonStyle(.plain)
    }

    private func rowLabel(_ row: VaultItem, trailing: String?) -> some View {
        HStack(spacing: Space.md) {
            ItemMonogram(row: row)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: row.item.title).font(.body.weight(.medium)).foregroundStyle(t.text)
                Text(verbatim: row.subtitle).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let trailing { Text(verbatim: trailing).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary) }
        }
        .padding(.horizontal, 16).padding(.vertical, 14)
        .frame(minHeight: 68)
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
                ZStack {
                    Circle().stroke(t.cardBorder, lineWidth: 5)
                    Circle().trim(from: 0, to: Double(score ?? 0) / 100).stroke(t.green, style: StrokeStyle(lineWidth: 5, lineCap: .round)).rotationEffect(.degrees(-90))
                    Text(verbatim: score.map(String.init) ?? "–").font(.headline.weight(.bold)).foregroundStyle(t.text)
                }
                .frame(width: button * 1.2, height: button * 1.2).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Health score").font(.body.weight(.medium)).foregroundStyle(t.text)
                    if let s { Text(verbatim: Self.issues(s)).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "chevron.right").font(.body.weight(.semibold)).foregroundStyle(t.textSecondary).accessibilityHidden(true)
            }
            .padding(.horizontal, 16).padding(.vertical, 14)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(t.cardBorder, lineWidth: 1))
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

/// PI-03c's empty content under the Home header: nothing in any vault yet.
private struct HomeEmpty: View {
    @Environment(\.theme) private var t
    let add: () -> Void
    var body: some View {
        VStack(spacing: Space.md) {
            Image(systemName: "key").font(.title).foregroundStyle(t.text)
                .frame(width: 64, height: 64).background(t.tile, in: RoundedRectangle(cornerRadius: 16, style: .continuous)).accessibilityHidden(true)
            Text("Nothing here yet").font(.title3.weight(.semibold)).foregroundStyle(t.text)
            Text("Add your first item, or import your passwords in the Pass app on your Mac. Everything is encrypted on this iPhone before it syncs.")
                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            Button(action: add) {
                Label("Add an item", systemImage: "plus").font(.body.weight(.semibold)).foregroundStyle(t.accentTextOn)
                    .frame(maxWidth: .infinity, minHeight: 50).background(t.accent, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            }
            .accessibilityIdentifier("home-empty-add")
            Text("Import on your Mac").font(.body.weight(.semibold)).foregroundStyle(t.textSecondary).padding(.top, Space.sm)
            Text("Pass for Mac › File › Import").font(.caption.monospaced()).foregroundStyle(t.textSecondary)
        }
        .padding(.top, Space.xxl).padding(.horizontal, Space.sm)
        .accessibilityElement(children: .contain).accessibilityIdentifier("home-empty")
    }
}
