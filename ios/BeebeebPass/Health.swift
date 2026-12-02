import SwiftUI

// Health: the PI-25 summary and the PI-25b lists (moved here unchanged from SettingsViews.swift, so Settings > Health
// opens the same screen), the store the Health tab and Home's score row read, and the Health tab (08).

/// Counts out of the health report JSON `{weak, reused, http, missing_2fa, old, breached}` (arrays or numbers).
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
    var total: Int { ["weak", "reused", "http", "missing_2fa", "old"].reduce(0) { $0 + count($1) } }
}

/// PI-25: health report.
struct HealthView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 30
    @ScaledMetric(relativeTo: .body) private var ring: CGFloat = 64
    @State private var sum: HealthSummary?
    @State private var err: String?
    @State private var checkedAt = Date()
    @Environment(\.dynamicTypeSize) private var typeSize
    private let rows: [(String, String, LocalizedStringResource, LocalizedStringResource)] = [
        ("weak", "exclamationmark.circle", "Weak passwords", "These passwords are easy to guess. Change them to something stronger."),
        ("reused", "heart", "Reused passwords", "These items use the same password. If one site leaks it, both are open."),
        ("old", "clock", "Not changed in a year", "These passwords have not changed for over a year."),
        ("missing_2fa", "clock", "Two-step sites, no code saved", "These sites offer two-factor sign-in, but it is not set up here.")]

    private func iconTile(_ icon: String, tint: Color? = nil, fill: Color? = nil) -> some View {
        Image(systemName: icon).font(.subheadline).foregroundStyle(tint ?? Color.primary).frame(width: tile, height: tile)
            .background(fill ?? t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
    }
    private var checkedLabel: String {
        // English keeps the frames' "2 Nov, 08:50"; every other language gets its own order and month names.
        let english = Locale.current.language.languageCode == .english
        return checkedAt.formatted(.dateTime.day().month(.abbreviated).hour().minute(.twoDigits).locale(english ? Locale(identifier: "en_GB") : .current))
            .replacingOccurrences(of: " at ", with: ", ")
    }

    /// PI-25b: the reused banner names how many items share a password ("These two items ...").
    private static func explain(_ k: String, _ text: LocalizedStringResource, _ n: Int) -> String {
        guard k == "reused", n > 1 else { return String(localized: text) }
        if n == 2 { return String(localized: "These two items use the same password. If one site leaks it, both are open.") }
        return String(localized: "These \(n) items use the same password. If one site leaks it, all of them are open.",
                      comment: "Health, reused passwords: n is 3 or more")
    }

    var body: some View {
        List {
            if let sum {
                let n = max(app.items.filter { $0.item.password != nil }.count, 1)
                let score = max(0, 100 - sum.total * 100 / (n * 2))
                Section {
                    // The ring beside the summary as PI-25 draws it; above it at the accessibility sizes.
                    let header = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 16)) : AnyLayout(HStackLayout(spacing: 16))
                    header {
                        ZStack {
                            Circle().stroke(t.separator, lineWidth: 6)
                            Circle().trim(from: 0, to: Double(score) / 100).stroke(t.green, style: StrokeStyle(lineWidth: 6, lineCap: .round)).rotationEffect(.degrees(-90))
                            Text(Double(score) / 100, format: .percent).font(.caption2.weight(.bold))
                        }.frame(width: ring, height: ring).padding(3).padding(.leading, 4)
                            .accessibilityElement(children: .ignore).accessibilityLabel("Health score")
                            .accessibilityValue(Text(Double(score) / 100, format: .percent)).accessibilityIdentifier("health-score")
                        VStack(alignment: .leading, spacing: 2) {
                            (sum.total == 0 ? Text("All healthy") : score >= 60 ? Text("Mostly healthy") : Text("Needs attention")).font(.headline)
                            Text("Checked on this device on \(checkedLabel).").font(.subheadline).foregroundStyle(t.textSecondary)
                        }.accessibilityElement(children: .combine).accessibilityIdentifier("health-summary")
                        if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
                }.listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
                Section {
                    ForEach(rows, id: \.0) { k, icon, title, explain in
                        NavigationLink { HealthFixView(title: String(localized: title), explain: Self.explain(k, explain, sum.ids(k).count), ids: sum.ids(k), generate: k == "reused") } label: {
                            HStack(spacing: 12) {
                                if k == "weak" { iconTile(icon, tint: t.redText, fill: t.red.opacity(0.15)) } else { iconTile(icon) }
                                Text(title).lineLimit(typeSize.isAccessibilitySize ? nil : 1); Spacer()
                                Text(verbatim: sum.count(k).formatted()).font(.caption).foregroundStyle(t.textSecondary).accessibilityIdentifier("health-\(k)")
                            }
                        }.accessibilityIdentifier("health-row-\(k)")
                    }
                } header: { Text("To fix").font(.footnote).textCase(.uppercase).sectionText() }
                Section {
                    HStack(spacing: 12) {
                        iconTile("shield", tint: t.green, fill: t.green.opacity(0.15))
                        VStack(alignment: .leading, spacing: 2) {
                            let b = sum.count("breached")
                            (b == 0 ? Text("No passwords found in breaches") : Text("^[\(b) password](inflect: true) found in breaches"))
                                .accessibilityValue(Text(verbatim: "\(b)")).accessibilityIdentifier("health-breached")
                            Text("Last checked \(checkedLabel)").font(.subheadline).foregroundStyle(t.textSecondary)
                        }
                        Spacer(minLength: 0)
                    }
                } header: { Text("Breaches").font(.footnote).textCase(.uppercase).sectionText() } footer: {
                    Text("Checks run on this device. Only a short hash prefix is sent to look up a breach list, never a password.").sectionText()
                }
            } else if let err { Section { ErrorLine(text: err) } }
            else { Section { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 40) }.listRowBackground(Color.clear) }
        }
        .bbList(t)
        .navigationTitle("Health").navigationBarTitleDisplayMode(.inline)
        .task {
            let s = app.session, ids = app.vaults.map(\.id)
            do { sum = HealthSummary(json: try await Task.detached { try s.healthReport(vaultIds: ids) }.value); checkedAt = Date() }
            catch { err = AppModel.message(error) }
        }
    }
}

/// PI-25b: the items behind one "To fix" row: the banner, then each item with a Change pill that opens it.
struct HealthFixView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let title: String, explain: String
    let ids: [String]
    /// PI-25b: the amber "Generate new passwords" button under the rows.
    var generate = false
    @State private var changing: VaultItem?
    @Environment(\.dynamicTypeSize) private var typeSize
    var body: some View {
        let rows = ids.compactMap { id in app.items.first { $0.id == id } }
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
                    NavigationLink { ItemView(row: r) } label: {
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
        .navigationDestination(item: $changing) { ItemView(row: $0) }
        .bbList(t).navigationTitle(Text(verbatim: title)).navigationBarTitleDisplayMode(.inline)
    }
}

/// One health report over every vault, for the Health tab and Home's score row. Dropped on lock and sign-out.
@MainActor
final class HealthStore: ObservableObject {
    static let shared = HealthStore()
    @Published var summary: HealthSummary?
    @Published var checkedAt: Date?
    /// Bumped by `clear()`: a report that began before it is not published.
    private var generation = 0

    /// Runs `healthReport` over every listed vault off the main actor. Never on a locked session.
    func refresh(app: AppModel) async {
        guard VaultIndex.canRefresh(stage: app.stage) else { return }
        let s = app.session, ids = app.vaults.map(\.id), gen = generation
        guard let json = try? await Task.detached(priority: .utility, operation: { try s.healthReport(vaultIds: ids) }).value,
              gen == generation, app.session === s, VaultIndex.canRefresh(stage: app.stage) else { return }
        summary = HealthSummary(json: json); checkedAt = Date()
    }

    func clear() {
        generation += 1
        summary = nil; checkedAt = nil
    }
}

/// The 0-100 health score: HealthView's formula, with breached passwords counted like the other flags.
enum HealthScore {
    static func score(_ s: HealthSummary, logins: Int) -> Int {
        let n = max(logins, 1)
        return min(100, max(0, 100 - (s.total + s.count("breached")) * 100 / (n * 2)))
    }
}

/// The Health tab (08).
struct HealthTabView: View {
    @Environment(\.theme) private var t
    var body: some View {
        Text("Health").font(.largeTitle.bold()).foregroundStyle(t.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.bg)
            .navigationTitle("Health")
    }
}
