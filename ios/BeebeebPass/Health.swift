import SwiftUI

// Health: the PI-25 summary and the PI-25b lists (moved here unchanged from SettingsViews.swift, so Settings > Health
// opens the same screen), the store the Health tab and Home's score row read, and the Health tab (08).

/// Counts out of the health report JSON `{weak, reused, http, missing2fa, old, breached}` (arrays or numbers).
struct HealthSummary {
    let obj: [String: Any]
    init(json: String) { obj = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any] ?? [:] }
    func count(_ k: String) -> Int { (obj[k] as? [Any])?.count ?? (obj[k] as? Int) ?? 0 }
    /// Item ids flagged under `k` (reused is a list of groups; flatten, first sight wins).
    func ids(_ k: String) -> [String] {
        var out: [String] = []
        func add(_ v: Any) {
            if let a = v as? [Any] { a.forEach(add) }
            else if let d = v as? [String: Any], let id = d["item_id"] as? String, !out.contains(id) { out.append(id) }
        }
        if let v = obj[k] { add(v) }
        return out
    }
    /// Items behind `k`: reused counts every item of every group, so a row's count equals the rows in its list.
    func itemCount(_ k: String) -> Int { obj[k] is [Any] ? ids(k).count : count(k) }
    /// The breach lookup did not run or stopped early (no corpus on the server, rate limit, offline): every other list is complete.
    var breachUnavailable: Bool { obj["breach_unavailable"] as? Bool ?? false }
    var total: Int { ["weak", "reused", "http", "missing2fa", "old"].reduce(0) { $0 + count($1) } }
    /// A local-only summary whose breach lookups failed: shown as "not available yet".
    func breachFailed() -> HealthSummary { var o = obj; o["breach_unavailable"] = true; return HealthSummary(obj: o) }
    init(obj: [String: Any]) { self.obj = obj }
}

/// Settings > Health: the same content as the Health tab (one copy of the logic).
struct HealthView: View {
    var body: some View { HealthTabView(showsAccount: false) }
}

/// PI-25b: the items behind one "To fix" row: the banner, then each item with a Change pill that opens it.
struct HealthFixView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let title: String, explain: String
    let ids: [String]
    @ObservedObject private var index = VaultIndex.shared
    @StateObject private var shares = ShareModel()
    /// PI-25b: the amber "Generate new passwords" button under the rows.
    var generate = false
    @State private var changing: VaultItem?
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        let rows = ids.compactMap { index.item(id: $0) }.filter { $0.item.type != "account" }
            .sorted { $0.item.title.localizedStandardCompare($1.item.title) == .orderedAscending }
        List {
            Section {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Image(systemName: "heart").font(.subheadline).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: title).font(.subheadline.weight(.semibold))
                        Text(verbatim: explain).font(.footnote).foregroundStyle(t.text)
                    }
                }.padding(.vertical, 2).listRowBackground(t.selection).accessibilityElement(children: .combine)
                    .accessibilityIdentifier("health-fix-banner")
            }
            Section {
                if rows.isEmpty { Text("Nothing to fix here.").foregroundStyle(.secondary).frame(maxWidth: .infinity) }
                ForEach(rows, id: \.id) { r in
                    NavigationLink { FocusedItemView(row: r).environmentObject(shares) } label: {
                        HStack(spacing: Space.sm) {
                            ItemMonogram(row: r)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: r.item.title).font(.body.weight(.medium)).lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                                Text(verbatim: r.subtitle).font(.subheadline).foregroundStyle(.secondary)
                                    .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                            }
                            Spacer(minLength: 0)
                            if app.mayWrite { Text("Change").font(.footnote.weight(.semibold)).foregroundStyle(.secondary) }
                        }
                    }.navigationLinkIndicatorVisibility(.hidden).accessibilityIdentifier("health-item-\(r.item.title)")
                }
            }
            if generate, app.mayWrite, let first = rows.first {
                Section {
                    PrimaryButton(title: String(localized: "Generate new passwords"), systemImage: "arrow.clockwise", id: "health-generate") { changing = first }
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
            }
        }
        .navigationDestination(item: $changing) { FocusedItemView(row: $0).environmentObject(shares) }
        .navigationTitle(Text(verbatim: title)).navigationBarTitleDisplayMode(.inline)
    }
}

/// One health report over every vault, for the Health tab and Home's score row. Dropped on lock and sign-out.
@MainActor
final class HealthStore: ObservableObject {
    static let shared = HealthStore()
    @Published var summary: HealthSummary?
    @Published var checkedAt: Date?
    @Published var failed = false
    /// The summary holds the local lists only; the breach lookups are still running.
    @Published var breachPending = false
    /// Bumped by `clear()`: a report that began before it is not published.
    private var generation = 0
    private var running = false
    private var rerun = false
    private var reportedCount = -1

    /// The Health tab opens often; the report syncs every vault and holds the core session for 120-300 ms, so it runs only
    /// when none is held, the item count changed, or the report is older than 10 minutes. Pull to refresh forces one.
    func refreshIfNeeded(app: AppModel, count: Int) async {
        if summary != nil, reportedCount == count, let at = checkedAt, Date().timeIntervalSince(at) < 600 { return }
        await refresh(app: app)
        reportedCount = count
    }

    /// Runs `healthReport` over every listed vault off the main actor. Never on a locked session.
    func refresh(app: AppModel) async {
        guard VaultIndex.canRefresh(stage: app.stage) else { return }
        // One report at a time; a request that arrives meanwhile (the item count changed) runs once more after it.
        if running { rerun = true; return }
        running = true
        repeat { rerun = false; await run(app: app) } while rerun
        running = false
    }

    private func run(app: AppModel) async {
        let s = app.session, ids = app.vaults.map(\.id), gen = generation
        // Right after an unlock no vault is listed yet: a report over nothing says all is healthy. The last vault gone (travel
        // mode): its numbers go too.
        guard !ids.isEmpty else { if summary != nil || failed { clear() }; return }
        let stopped = app.readOnly || app.syncStopped && !PassAccessStore.readsOpen   // no pull is answered: the copies on this iPhone are the vault
        // Health slow: the local lists (weak, reused, old, ...) come from the copies at once; the breach lookups follow.
        if stopped || summary == nil && !app.localUnlocked {
            let json = await Task.detached(priority: .userInitiated) { () -> String? in
                var list: [HealthItem] = []
                for id in ids { list += (ItemCache.rawItems(session: s, vaultId: id) ?? []).map { HealthItem(vaultId: id, itemId: $0.id, item: $0.json) } }
                return list.isEmpty ? nil : try? s.healthReportOf(items: list)
            }.value
            guard gen == generation, app.session === s, VaultIndex.canRefresh(stage: app.stage) else { return }
            if stopped {
                breachPending = false
                guard let json else { failed = summary == nil; return }
                failed = false; summary = HealthSummary(json: json).breachFailed(); checkedAt = Date()
                return
            }
            if summary == nil, let json { summary = HealthSummary(json: json); breachPending = true }
        }
        let json = await Perf.time("health.report") { try? await Task.detached(priority: .utility, operation: { try s.healthReport(vaultIds: ids) }).value }
        guard gen == generation, app.session === s, VaultIndex.canRefresh(stage: app.stage) else { return }
        breachPending = false
        guard let json else { failed = summary == nil; if summary != nil { summary = summary.map { $0.breachFailed() } }; return }
        failed = false; summary = HealthSummary(json: json); checkedAt = Date()
    }

    func clear() {
        generation += 1
        reportedCount = -1
        summary = nil; checkedAt = nil; failed = false; breachPending = false
    }
}

/// The 0-100 health score: HealthView's formula, with breached passwords counted like the other flags.
enum HealthScore {
    static func score(_ s: HealthSummary, logins: Int) -> Int {
        let n = max(logins, 1)
        return min(100, max(0, 100 - (s.total + s.count("breached")) * 100 / (n * 2)))
    }
}

/// The Health tab (08), also Settings > Health: score gauge, the five checks, the hash-prefix note. One inset-grouped
/// system List under a large-title bar (P1W-15); the account avatar leads the bar on the tab.
struct HealthTabView: View {
    @Environment(\.appHandle) private var handle
    private var app: AppModel { handle.model! }
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @ObservedObject private var store = HealthStore.shared
    @ObservedObject private var index = VaultIndex.shared
    @ObservedObject private var access = PassAccessStore.shared
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 36
    @ScaledMetric(relativeTo: .largeTitle) private var gauge: CGFloat = 64
    /// The tab shows the avatar; Settings > Health keeps its back button.
    var showsAccount = true

    private struct Row { let key: String, symbol: String, title: LocalizedStringResource, sub: LocalizedStringResource, explain: LocalizedStringResource }
    /// Static: a stored array of LocalizedStringResource is not comparable, so as a property it made SwiftUI re-run this body
    /// every time MainTabs rebuilt it (once per tab switch, measured).
    private static let rows: [Row] = [
        Row(key: "breached", symbol: "exclamationmark.shield", title: "Breached sites", sub: "Change these first", explain: "These passwords appeared in a known breach. Change them first."),
        Row(key: "weak", symbol: "exclamationmark.circle", title: "Weak passwords", sub: "Short or easy to guess", explain: "These passwords are easy to guess. Change them to something stronger."),
        Row(key: "reused", symbol: "heart", title: "Reused passwords", sub: "Same password, several sites", explain: "These items use the same password. If one site leaks it, they are all open."),
        Row(key: "missing2fa", symbol: "lock.shield", title: "Two-factor code available", sub: "Add a one-time code", explain: "These sites offer two-factor, but it is not set up here."),
        Row(key: "old", symbol: "clock", title: "Not changed in a year", sub: "Older than 12 months", explain: "These passwords have not changed for over a year.")]

    private func tint(_ k: String) -> (fill: Color, text: Color) {
        switch k {
        case "breached": return (t.redTint, t.redText)
        case "weak", "reused": return (t.accentTint, t.text)
        case "missing2fa": return (Color.blue.opacity(0.18), Color.blue)
        default: return (t.tile, t.textSecondary)
        }
    }

    private func verdict(_ issues: Int, _ score: Int) -> LocalizedStringResource {
        issues == 0 ? "All healthy" : score >= 60 ? "Strong, with a few things to fix" : "Needs attention"
    }

    var body: some View {
        let _ = Perf.body("Health", index.all.count)
        Group {
            if access.noCopy { NoCopyView().environmentObject(app) } else { list }
        }
    }

    private var list: some View {
        List {
            if index.all.isEmpty && !index.loading {
                // No items: a system empty state, not a score of 100 over nothing (Guus on 2069).
                Section {
                    ContentUnavailableView("Nothing to check yet", systemImage: "checkmark.shield",
                                           description: Text("Once you add or import passwords, Health finds the weak, reused and breached ones."))
                        .listRowBackground(Color.clear).accessibilityIdentifier("health-empty")
                }
            } else if let sum = store.summary { content(sum) }
            else if store.failed {
                Section { Text("Could not check your passwords. Pull down to try again.").foregroundStyle(.secondary) }
            } else {
                Section {
                    HStack(spacing: 12) { ProgressView(); Text("Checking your passwords").foregroundStyle(.secondary) }
                        .frame(maxWidth: .infinity).padding(.vertical, 12).accessibilityIdentifier("health-tab-loading")
                }
            }
        }
        .navigationTitle("Health")
        .navigationBarTitleDisplayMode(showsAccount ? .large : .inline)
        .toolbar { if showsAccount { ToolbarItem(placement: .topBarLeading) { AccountMenuButton() } } }
        .refreshable { await store.refresh(app: app) }
        .task { await store.refreshIfNeeded(app: app, count: index.all.count) }
        .onChange(of: index.all.isEmpty) { _, empty in
            if empty { Task { await store.refreshIfNeeded(app: app, count: 0) } }
        }
    }

    @ViewBuilder private func content(_ sum: HealthSummary) -> some View {
        let logins = index.all.filter { $0.item.type == "login" }.count
        let score = HealthScore.score(sum, logins: logins)
        let offline = app.localUnlocked
        let issues = sum.total + (offline ? 0 : sum.count("breached"))
        Section {
            let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.md)) : AnyLayout(HStackLayout(spacing: Space.md))
            layout {
                ZStack {
                    Circle().stroke(t.green.opacity(0.2), lineWidth: 8)
                    Circle().trim(from: 0, to: Double(score) / 100).stroke(t.green, style: StrokeStyle(lineWidth: 8, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                    Text(verbatim: "\(score)").font(.title2.weight(.semibold)).minimumScaleFactor(0.5).lineLimit(1)
                }
                .padding(4).frame(width: min(gauge, 96), height: min(gauge, 96))
                VStack(alignment: .leading, spacing: 2) {
                    Text(verdict(issues, score)).font(.headline)
                    Text("Checked on this iPhone · \(index.all.filter { $0.item.type != "account" }.count) items").font(.subheadline).foregroundStyle(.secondary)
                }
            }
            .accessibilityElement(children: .ignore).accessibilityLabel(Text("Health score \(score) of 100"))
            .accessibilityIdentifier("health-tab-score")
        }
        Section {
            ForEach(Self.rows, id: \.key) { r in row(r, sum, offline: offline) }
        } header: { Text("To fix") } footer: {
            Text("Breach checks send only the first 5 characters of a hash. Nothing readable about a password leaves this iPhone.")
        }
    }

    @ViewBuilder private func row(_ r: Row, _ sum: HealthSummary, offline: Bool) -> some View {
        let noCheck = r.key == "breached" && offline
        let unavailable = r.key == "breached" && !offline && sum.breachUnavailable
        let pending = r.key == "breached" && !offline && store.breachPending
        let n = sum.itemCount(r.key), c = tint(r.key)
        let label: some View = HStack(spacing: 12) {
            Image(systemName: noCheck || unavailable ? "icloud.slash" : r.symbol).font(.body.weight(.semibold))
                .foregroundStyle(noCheck || unavailable ? t.textSecondary : c.text).frame(width: tile, height: tile)
                .background(noCheck || unavailable ? t.tile : c.fill, in: RoundedRectangle(cornerRadius: tile * 0.28, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(noCheck ? "Breach check needs sync" : unavailable ? "Breach check not available yet" : String(localized: r.title)).font(.body)
                Text(noCheck ? "Sync to check breaches" : pending ? "Checking known breaches" : unavailable ? "Pull down to retry later" : String(localized: r.sub)).font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            if pending { ProgressView().accessibilityIdentifier("health-breach-pending") }
            else if !noCheck && !(unavailable && n == 0) { Text(verbatim: n.formatted()).foregroundStyle(.secondary) }
        }
        if noCheck || pending || (unavailable && n == 0) {
            label.accessibilityElement(children: .combine).accessibilityIdentifier("health-tab-breached")
        } else {
            NavigationLink {
                HealthFixView(title: String(localized: r.title), explain: Self.explain(r, n), ids: sum.ids(r.key), generate: r.key == "reused")
            } label: { label }
                .accessibilityValue(Text(verbatim: "\(n)")).accessibilityIdentifier("health-tab-\(r.key)")
        }
    }

    private static func explain(_ r: Row, _ n: Int) -> String {
        guard r.key == "reused", n == 2 else { return String(localized: r.explain) }
        return String(localized: "These two items use the same password. If one site leaks it, both are open.")
    }
}
