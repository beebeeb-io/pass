import SwiftUI

/// Builds the Activity feed: every revision of every item, newest first. Needs only the uniffi history export.
@MainActor
final class ActivityModel: ObservableObject {
    @Published var entries: [ActivityEntry] = []
    @Published var loading = false

    func load(app: AppModel) async {
        guard let v = app.selected else { entries = []; return }
        let s = app.session, items = app.items
        loading = true; defer { loading = false }
        let out: [ActivityEntry] = await Task.detached(priority: .userInitiated) {
            var all: [ActivityEntry] = []
            for row in items {
                let revs = ((try? s.itemHistory(vaultId: v.id, itemId: row.id)).flatMap { try? Decode.revisions($0) }) ?? []
                // History holds the past revisions only; the current copy is the newest line.
                let head: [(Int64, PassItem)] = revs.first?.item == row.item ? [] : [(row.item.updated, row.item)]
                let chain: [(Int64, PassItem)] = head + revs.map { ($0.createdAt, $0.item) }
                for (i, c) in chain.enumerated() {
                    let prev = i + 1 < chain.count ? chain[i + 1].1 : nil
                    all.append(ActivityEntry(id: "\(row.id)-\(i)", itemId: row.id, title: c.1.title,
                                             kind: prev == nil ? "created" : "edited",
                                             detail: Self.describe(c.1, prev), at: prev == nil ? c.1.created : c.0))
                }
            }
            // The current copy can repeat the newest history row; keep one line per item and time.
            var seen = Set<String>()
            return all.sorted { $0.at > $1.at }.filter { seen.insert("\($0.itemId)-\($0.at / 2000)").inserted }
        }.value
        entries = out
    }

    nonisolated static func describe(_ new: PassItem, _ old: PassItem?) -> String {
        guard let old else { return "Added \(new.typeLabel.lowercased())" }
        var changed: [String] = []
        if new.title != old.title { changed.append("title") }
        let names = Set(new.fields.map(\.name)).union(old.fields.map(\.name))
        for n in names.sorted() where new.field(n) != old.field(n) { changed.append(n) }
        if new.urls != old.urls { changed.append("website") }
        if new.notes != old.notes { changed.append("notes") }
        if new.totp != old.totp { changed.append("one-time code") }
        return changed.isEmpty ? "Edited" : "Changed " + changed.joined(separator: ", ")
    }
}

/// PI-14: one request an agent made and how it ended. Public fields only: the item's title, the field's name, the
/// tool and device that asked, the time and the outcome. Never a value.
struct AgentRequest: Identifiable {
    enum Outcome: String {
        case released = "Released", timedOut = "Timed out", denied = "Denied", notDelivered = "Not delivered"
        var symbol: String {
            switch self {
            case .released: "checkmark"
            case .timedOut: "clock"
            case .denied: "xmark"
            case .notDelivered: "info.circle"
            }
        }
        /// The chip that lists it besides All: Failed holds both ways a request can end without an answer.
        var chip: String {
            switch self {
            case .released: "Released"
            case .denied: "Denied"
            case .timedOut, .notDelivered: "Failed"
            }
        }
    }
    let id: Int
    let title, field, requester: String
    let at: Date
    let outcome: Outcome

    #if DEBUG
    /// DEBUG stage for PI-14: SIMCTL_CHILD_BB_DEBUG_ACTIVITY=agents lists the frame's rows (the board's own demo
    /// log) with the frame's day as "today". No agent-request source exists yet, so nothing else feeds these rows.
    static var debugFixture: (now: Date, rows: [AgentRequest])? {
        guard ProcessInfo.processInfo.environment["BB_DEBUG_ACTIVITY"] == "agents" else { return nil }
        func at(_ day: Int, _ month: Int, _ h: Int, _ m: Int, _ s: Int) -> Date {
            Calendar.current.date(from: DateComponents(year: 2026, month: month, day: day, hour: h, minute: m, second: s)) ?? Date()
        }
        let mac = "bb on Studio-Mac", mbp = "bb on Mara-MBP"
        return (at(2, 11, 9, 41, 59), [
            AgentRequest(id: 1, title: "Deploy keys", field: "API_TOKEN", requester: mac, at: at(2, 11, 9, 41, 38), outcome: .released),
            AgentRequest(id: 2, title: "Deploy keys", field: "REGISTRY_TOKEN", requester: mac, at: at(2, 11, 9, 12, 7), outcome: .timedOut),
            AgentRequest(id: 3, title: "Staging admin", field: "password", requester: mbp, at: at(1, 11, 17, 56, 31), outcome: .denied),
            AgentRequest(id: 4, title: "build-01", field: "password", requester: mac, at: at(1, 11, 14, 3, 19), outcome: .released),
            AgentRequest(id: 5, title: "Deploy keys", field: "API_TOKEN", requester: mbp, at: at(1, 11, 10, 22, 44), outcome: .notDelivered),
            AgentRequest(id: 6, title: "Payroll", field: "password", requester: mac, at: at(30, 10, 16, 40, 5), outcome: .released),
            AgentRequest(id: 7, title: "Domain registrar", field: "password", requester: mac, at: at(30, 10, 11, 15, 50), outcome: .denied),
        ])
    }
    #endif
}

/// PI-14: Activity list; PI-14b when empty. Grouped by day.
struct ActivityView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var model = ActivityModel()
    @State private var chip = "All"
    @ScaledMetric(relativeTo: .title2) private var emptyTile: CGFloat = 52
    private static let chips = ["All", "Released", "Denied", "Failed"]

    /// Agent requests and the moment that counts as now for their day labels. nil = no source (NEEDS DATA): every
    /// build but a DEBUG one started with BB_DEBUG_ACTIVITY=agents, which lists PI-14's rows.
    private let agents: (now: Date, rows: [AgentRequest])? = {
        #if DEBUG
        return AgentRequest.debugFixture
        #else
        return nil
        #endif
    }()

    private var shown: [ActivityEntry] {
        // Agent requests have no source on this build (NEEDS DATA): only All lists the change feed.
        agents == nil && chip == "All" ? model.entries : []
    }
    private var shownAgents: [AgentRequest] {
        (agents?.rows ?? []).filter { chip == "All" || $0.outcome.chip == chip }.sorted { $0.at > $1.at }
    }
    /// PI-14's day groups: "TODAY, 2 NOV", "YESTERDAY, 1 NOV", then "FRI 30 OCT".
    private var agentDays: [(String, [AgentRequest])] {
        guard let now = agents?.now else { return [] }
        let cal = Calendar.current
        let short = DateFormatter(); short.dateFormat = "d MMM"
        let long = DateFormatter(); long.dateFormat = "EEE d MMM"
        let today = cal.startOfDay(for: now)
        var order: [Date] = []
        var buckets: [Date: [AgentRequest]] = [:]
        for r in shownAgents {
            let d = cal.startOfDay(for: r.at)
            if buckets[d] == nil { order.append(d) }
            buckets[d, default: []].append(r)
        }
        return order.map { d in
            let back = cal.dateComponents([.day], from: d, to: today).day
            let label = back == 0 ? "Today, \(short.string(from: d))" : back == 1 ? "Yesterday, \(short.string(from: d))" : long.string(from: d)
            return (label.uppercased(), buckets[d] ?? [])
        }
    }
    private var days: [(String, [ActivityEntry])] {
        let cal = Calendar.current
        let f = DateFormatter(); f.dateFormat = "EEE, d MMM"
        var order: [Date] = []
        var buckets: [Date: [ActivityEntry]] = [:]
        for e in shown {
            let d = cal.startOfDay(for: Date(timeIntervalSince1970: Double(e.at) / 1000))
            if buckets[d] == nil { order.append(d) }
            buckets[d, default: []].append(e)
        }
        return order.map { d in
            let label = cal.isDateInToday(d) ? "Today, \(d.formatted(.dateTime.day().month(.abbreviated)))"
                : cal.isDateInYesterday(d) ? "Yesterday, \(d.formatted(.dateTime.day().month(.abbreviated)))" : f.string(from: d)
            return (label.uppercased(), buckets[d] ?? [])
        }
    }

    var body: some View {
        if app.localUnlocked { localBody } else { accountBody }
    }

    /// PI-O07: a local vault has no feed; the Offline pill and the needs-sync card under the large title.
    private var localBody: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.sm) {
                OfflinePill()
                Text("On this iPhone only").font(.body).foregroundStyle(t.textSecondary)
                    .accessibilityIdentifier("local-only-label")
                Spacer(minLength: 0)
            }.padding(.horizontal, Space.lg).padding(.top, Space.sm)
            NeedsSyncCard(area: "Activity", title: "Activity needs sync", icon: "waveform.path.ecg",
                          message: "Activity across your devices and agent approvals need a Beebeeb account. Your vault stays encrypted; we still can't read it.", largeTitle: true)
        }
        .background(t.surface)
        .navigationTitle("Activity").navigationBarTitleDisplayMode(.large).toolbarVisibility(.visible, for: .navigationBar)
    }

    private var accountBody: some View {
      GeometryReader { geo in
        List {
            // In the section header, not in rows: an inset-grouped row clips to its rounded corners, which cut the
            // subtitle's first letter at the list margin (PI-14, PI-14b).
            Section {
            } header: {
              VStack(alignment: .leading, spacing: Space.md) {
                Text("Every request an agent made, and what you answered.").font(.body).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("activity-subtitle")
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.sm) {
                        ForEach(Self.chips, id: \.self) { c in
                            Button { chip = c } label: {
                                Text(c).font(.subheadline.weight(.semibold))
                                    .foregroundStyle(chip == c ? t.surface : t.textSecondary)
                                    .padding(.horizontal, 14).padding(.vertical, 7)
                                    .background(chip == c ? t.text : t.badge, in: Capsule())
                            }
                            .buttonStyle(.plain)
                                .accessibilityIdentifier("activity-chip-\(c)")
                        }
                    }
                }
              }
              .textCase(nil).listRowInsets(EdgeInsets())
            }
            .listSectionSeparator(.hidden)
            if shown.isEmpty && shownAgents.isEmpty {
                Section {
                    Group {
                        if model.loading {
                            ProgressView().frame(maxWidth: .infinity)
                        } else {
                            // PI-14b: the pulse on a rounded grey tile, in the middle of the space under the chips.
                            ContentUnavailableView {
                                VStack(spacing: Space.lg) {
                                    Image(systemName: "waveform.path.ecg").font(.title2).foregroundStyle(t.text)
                                        .frame(width: emptyTile, height: emptyTile)
                                        .background(t.badge, in: RoundedRectangle(cornerRadius: Radius.xl))
                                        .accessibilityHidden(true)
                                    Text("No requests yet").font(.title2.weight(.bold))
                                }
                            } description: {
                                Text("When a CLI or an agent asks for a value, the request and your answer are listed here. The value itself never is.")
                            }
                        }
                    }
                    .frame(maxWidth: .infinity,
                           minHeight: max(280, geo.size.height + geo.safeAreaInsets.top + geo.safeAreaInsets.bottom - 395))
                    .accessibilityIdentifier("activity-empty")
                    .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
            }
            ForEach(days, id: \.0) { label, rows in
                Section(label) {
                    ForEach(rows) { e in
                        row(e).accessibilityElement(children: .combine).accessibilityIdentifier("activity-row-\(e.title)")
                            .listRowBackground(t.card)
                    }
                }
            }
            ForEach(agentDays, id: \.0) { label, rows in
                Section(label) {
                    ForEach(rows) { r in
                        agentRow(r).accessibilityElement(children: .combine)
                            .accessibilityIdentifier("activity-row-\(r.title)")
                            .listRowBackground(t.card)
                    }
                }
            }
        }
        // PI-14: the grouped page colour behind the cards, so the day groups read as cards in light mode too.
        .listStyle(.insetGrouped).scrollContentBackground(.hidden).background(t.bg)
      }
        .navigationTitle("Activity").navigationBarTitleDisplayMode(.large).toolbarVisibility(.visible, for: .navigationBar)
        // Reloads when the vault or its item list changes (a vault switch in Settings), not only on first show.
        .task(id: ["\(String(describing: app.selected?.id))"] + app.items.map { "\($0.id)" }) { await model.load(app: app) }
        .refreshable { await model.load(app: app) }
    }

    private func row(_ e: ActivityEntry) -> some View {
        let created = e.kind == "created"
        return HStack(spacing: Space.md) {
            IconTile(systemName: created ? "plus" : "pencil")
            VStack(alignment: .leading, spacing: 2) {
                Text(e.title).font(.body.weight(.medium)).lineLimit(1)
                Text("\(e.detail) · \(time(e.at))").font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer(minLength: Space.sm)
            Text(created ? "Added" : "Edited").font(.caption.weight(.semibold))
                .padding(.horizontal, 10).padding(.vertical, 4)
                .background(created ? t.green.opacity(0.15) : t.badge, in: Capsule())
                .foregroundStyle(created ? t.green : t.textSecondary)
        }
    }
    /// PI-14: status tile, the item's title with the field's name in mono, "<tool> on <device> · time", and the
    /// outcome badge. Released is green, Not delivered red, Timed out and Denied neutral.
    private func agentRow(_ r: AgentRequest) -> some View {
        let tone: Color? = r.outcome == .released ? t.green : r.outcome == .notDelivered ? t.red : nil
        return HStack(spacing: Space.md) {
            IconTile(systemName: r.outcome.symbol, tint: tone ?? t.text, fill: tone?.opacity(0.15))
            VStack(alignment: .leading, spacing: 2) {
                Text("\(Text(r.title).font(.body.weight(.medium))) \(Text(r.field).font(.caption.monospaced()).foregroundStyle(t.textSecondary))")
                    .lineLimit(1)
                Text("\(r.requester) · \(time(Int64(r.at.timeIntervalSince1970 * 1000)))").font(.subheadline)
                    .foregroundStyle(t.textSecondary).lineLimit(1)
            }
            // The badge keeps its width; the two lines take the rest, so the time is cut only beside a wide badge.
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(r.outcome.rawValue).font(.caption.weight(.semibold)).lineLimit(1).fixedSize()
                .padding(.horizontal, 10).padding(.vertical, 4)
                .background(tone?.opacity(0.15) ?? t.badge, in: Capsule())
                .foregroundStyle(r.outcome == .notDelivered ? t.redText : tone ?? t.text)
        }
    }
    private func time(_ ms: Int64) -> String {
        let f = DateFormatter(); f.dateFormat = "HH:mm:ss"
        return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
}
