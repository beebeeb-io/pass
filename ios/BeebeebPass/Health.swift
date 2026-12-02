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
    var total: Int { ["weak", "reused", "http", "missing2fa", "old"].reduce(0) { $0 + count($1) } }
}

/// Settings > Health: the same content as the Health tab (one copy of the logic).
struct HealthView: View {
    var body: some View { HealthTabView() }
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
        let rows = ids.compactMap { index.item(id: $0) }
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
                if rows.isEmpty { Text("Nothing to fix here.").foregroundStyle(t.textSecondary).frame(maxWidth: .infinity) }
                ForEach(rows, id: \.id) { r in
                    NavigationLink { FocusedItemView(row: r).environmentObject(shares) } label: {
                        HStack(spacing: Space.sm) {
                            IconTile(text: String(r.item.title.prefix(1)).uppercased())
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: r.item.title).font(.body.weight(.medium)).lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                                Text(verbatim: r.subtitle).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                                    .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
                            }
                            Spacer(minLength: 0)
                            Text("Change").font(.footnote.weight(.semibold)).padding(.horizontal, 12).padding(.vertical, 6)
                                .background(t.tile, in: Capsule())
                        }
                    }.navigationLinkIndicatorVisibility(.hidden).accessibilityIdentifier("health-item-\(r.item.title)")
                }
            }
            if generate, let first = rows.first {
                Section {
                    PrimaryButton(title: String(localized: "Generate new passwords"), systemImage: "arrow.clockwise", id: "health-generate") { changing = first }
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                }
            }
        }
        .navigationDestination(item: $changing) { FocusedItemView(row: $0).environmentObject(shares) }
        .bbList(t).navigationTitle(Text(verbatim: title)).navigationBarTitleDisplayMode(.inline)
    }
}

/// An item opened from a list that spans vaults: its vault is made the selected one (app.focus) before ItemView reads it.
private struct FocusedItemView: View {
    @EnvironmentObject var app: AppModel
    let row: VaultItem
    @State private var ready = false
    var body: some View {
        Group {
            if ready { ItemView(row: row) } else { ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity) }
        }.task { await app.focus(vaultOf: row); ready = true }
    }
}

/// One health report over every vault, for the Health tab and Home's score row. Dropped on lock and sign-out.
@MainActor
final class HealthStore: ObservableObject {
    static let shared = HealthStore()
    @Published var summary: HealthSummary?
    @Published var checkedAt: Date?
    @Published var failed = false
    /// Bumped by `clear()`: a report that began before it is not published.
    private var generation = 0

    /// Runs `healthReport` over every listed vault off the main actor. Never on a locked session.
    func refresh(app: AppModel) async {
        guard VaultIndex.canRefresh(stage: app.stage) else { return }
        let s = app.session, ids = app.vaults.map(\.id), gen = generation
        let json = try? await Task.detached(priority: .utility, operation: { try s.healthReport(vaultIds: ids) }).value
        guard gen == generation, app.session === s, VaultIndex.canRefresh(stage: app.stage) else { return }
        guard let json else { failed = summary == nil; return }
        failed = false; summary = HealthSummary(json: json); checkedAt = Date()
    }

    func clear() {
        generation += 1
        summary = nil; checkedAt = nil; failed = false
    }
}

/// The 0-100 health score: HealthView's formula, with breached passwords counted like the other flags.
enum HealthScore {
    static func score(_ s: HealthSummary, logins: Int) -> Int {
        let n = max(logins, 1)
        return min(100, max(0, 100 - (s.total + s.count("breached")) * 100 / (n * 2)))
    }
}

/// The half-ring gauge: a 180-degree arc, filled to the score, the number inside.
private struct GaugeArc: Shape {
    var fraction: Double
    func path(in r: CGRect) -> Path {
        let c = CGPoint(x: r.midX, y: r.maxY), rad = r.width / 2
        var p = Path()
        p.addArc(center: c, radius: rad, startAngle: .degrees(180), endAngle: .degrees(180 + 180 * min(max(fraction, 0), 1)), clockwise: false)
        return p
    }
}

/// The Health tab (08), also Settings > Health: score gauge, the five checks, the hash-prefix note.
struct HealthTabView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @ObservedObject private var store = HealthStore.shared
    @ObservedObject private var index = VaultIndex.shared
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 44
    @ScaledMetric(relativeTo: .largeTitle) private var gauge: CGFloat = 220

    private struct Row { let key: String, title: LocalizedStringResource, sub: LocalizedStringResource, explain: LocalizedStringResource }
    private let rows: [Row] = [
        Row(key: "breached", title: "Breached sites", sub: "Change these first", explain: "These passwords appeared in a known breach. Change them first."),
        Row(key: "weak", title: "Weak passwords", sub: "Short or easy to guess", explain: "These passwords are easy to guess. Change them to something stronger."),
        Row(key: "reused", title: "Reused passwords", sub: "Same password, several sites", explain: "These items use the same password. If one site leaks it, they are all open."),
        Row(key: "missing2fa", title: "Two-step code available", sub: "Add a one-time code", explain: "These sites offer two-factor sign-in, but it is not set up here."),
        Row(key: "old", title: "Not changed in a year", sub: "Older than 12 months", explain: "These passwords have not changed for over a year.")]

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
        ScrollView {
            VStack(spacing: Space.md) {
                if let sum = store.summary { content(sum) }
                else if store.failed { ErrorLine(text: String(localized: "Could not check your passwords. Pull down to try again.")) }
                else {
                    PassCard {
                        HStack(spacing: 12) { ProgressView(); Text("Checking your passwords").foregroundStyle(t.textSecondary) }
                            .frame(maxWidth: .infinity).padding(.vertical, 40)
                    }.accessibilityIdentifier("health-tab-loading")
                }
            }.padding(.horizontal, 16).padding(.bottom, 120)
        }
        .background(t.bg)
        .navigationTitle("Health")
        .refreshable { await store.refresh(app: app) }
        .task { await store.refresh(app: app) }
    }

    @ViewBuilder private func content(_ sum: HealthSummary) -> some View {
        let logins = index.all.filter { $0.item.type == "login" }.count
        let score = HealthScore.score(sum, logins: logins)
        let offline = app.localUnlocked
        let issues = sum.total + (offline ? 0 : sum.count("breached"))
        PassCard {
            VStack(spacing: 10) {
                ZStack(alignment: .bottom) {
                    GaugeArc(fraction: 1).stroke(t.separator, style: StrokeStyle(lineWidth: 20, lineCap: .round))
                    GaugeArc(fraction: Double(score) / 100).stroke(t.green, style: StrokeStyle(lineWidth: 20, lineCap: .round))
                    Text(verbatim: "\(score)").font(.system(.largeTitle, design: .default).weight(.bold)).foregroundStyle(t.text).padding(.bottom, 4)
                }
                .padding(10).frame(width: gauge, height: gauge / 2 + 10)
                .accessibilityElement(children: .ignore).accessibilityLabel(Text("Health score \(score) of 100"))
                .accessibilityIdentifier("health-tab-score")
                Text(verdict(issues, score)).font(.headline).multilineTextAlignment(.center).foregroundStyle(t.text)
                Text("Checked on this iPhone · \(index.all.count) items").font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
                    .multilineTextAlignment(.center)
            }.frame(maxWidth: .infinity).padding(.vertical, 24).padding(.horizontal, 12)
        }
        PassCard {
            ForEach(Array(rows.enumerated()), id: \.element.key) { i, r in
                if i > 0 { Rectangle().fill(t.cardBorder).frame(height: 1).accessibilityHidden(true) }
                row(r, sum, offline: offline)
            }
        }
        Text("Breach checks send only the first 5 characters of a hash. Nothing readable about a password leaves this iPhone.")
            .font(.footnote.monospaced()).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 6)
    }

    @ViewBuilder private func row(_ r: Row, _ sum: HealthSummary, offline: Bool) -> some View {
        let noCheck = r.key == "breached" && offline
        let n = sum.itemCount(r.key), c = tint(r.key)
        let label: some View = HStack(spacing: 14) {
            Group {
                if noCheck { Image(systemName: "icloud.slash").font(.headline) } else { Text(verbatim: n.formatted()).font(.title3.weight(.bold)) }
            }
            .foregroundStyle(noCheck ? t.textSecondary : c.text).frame(width: tile, height: tile).background(noCheck ? t.tile : c.fill, in: RoundedRectangle(cornerRadius: Radius.lg))
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(noCheck ? "Breach check needs sync" : String(localized: r.title)).font(.body.weight(.medium)).foregroundStyle(t.text)
                Text(noCheck ? "Sync to check breaches" : String(localized: r.sub)).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
            if !noCheck { Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textTertiary).accessibilityHidden(true) }
        }.padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        if noCheck {
            label.accessibilityElement(children: .combine).accessibilityIdentifier("health-tab-breached")
        } else {
            NavigationLink {
                HealthFixView(title: String(localized: r.title), explain: Self.explain(r, n), ids: sum.ids(r.key), generate: r.key == "reused")
            } label: { label }
                .buttonStyle(.plain).accessibilityValue(Text(verbatim: "\(n)")).accessibilityIdentifier("health-tab-\(r.key)")
        }
    }

    private static func explain(_ r: Row, _ n: Int) -> String {
        guard r.key == "reused", n == 2 else { return String(localized: r.explain) }
        return String(localized: "These two items use the same password. If one site leaks it, both are open.")
    }
}
