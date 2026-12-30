import BeebeebWide
import SwiftUI

/// Builds the Activity feed: every revision of every item, newest first. Needs only the uniffi history export.
@MainActor
final class ActivityModel: ObservableObject {
    @Published var entries: [ActivityEntry] = []
    @Published var loading = false
    @Published private(set) var more = false
    @Published private(set) var failed = false
    @Published private(set) var reading = false

    /// The items of the open vault, newest change first, and the lines read so far for the items that were asked.
    private var order: [VaultItem] = []
    private var read: [String: [ActivityEntry]] = [:]
    private var asked = 0
    private var generation = 0

    func load(app: AppModel) async {
        generation += 1
        let gen = generation
        guard app.selected != nil else {
            order = []; read = [:]; asked = 0
            entries = []; loading = false; more = false; failed = false; reading = false
            return
        }
        order = app.items.sorted { $0.item.updated > $1.item.updated }
        read = [:]
        asked = 0
        failed = false
        more = false
        // One line from each row alone, so the list stands there before any request.
        var first: [ActivityEntry] = []
        for row in order {
            let it = row.item
            let created = it.updated - it.created < 2000
            first.append(ActivityEntry(id: "\(row.id)-first", itemId: row.id, title: it.title,
                                       kind: created ? "created" : "edited",
                                       detail: created ? Self.describe(it, nil) : String(localized: "Edited", comment: "Activity: an item changed, no part named"),
                                       at: created ? it.created : it.updated))
        }
        entries = first.sorted { $0.at > $1.at }
        loading = entries.isEmpty
        await older(app: app)
        if generation == gen { loading = false }
    }

    private static func firstLine(_ row: VaultItem) -> ActivityEntry {
        let it = row.item
        let created = it.updated - it.created < 2000
        return ActivityEntry(id: "\(row.id)-first", itemId: row.id, title: it.title,
                             kind: created ? "created" : "edited",
                             detail: created ? describe(it, nil) : String(localized: "Edited", comment: "Activity: an item changed, no part named"),
                             at: created ? it.created : it.updated)
    }

    private func publish() {
        var lines: [ActivityEntry] = []
        for row in order {
            if let history = read[row.id] { lines += history } else { lines.append(Self.firstLine(row)) }
        }
        entries = Self.shown(order: order.map { (id: $0.id, updated: $0.item.updated) }, asked: asked, lines: lines)
        more = asked < order.count
    }

    /// Asks the next 50 items of `order`, at most 4 at the same time (the offline vault one after another).
    func older(app: AppModel) async {
        let gen = generation
        let s = app.session
        guard app.stage == .unlocked else { return }
        let slice = Array(order.dropFirst(asked).prefix(50))
        guard !slice.isEmpty else { more = false; return }
        let through = asked + slice.count
        let limit = app.localUnlocked ? 1 : 4
        reading = true
        defer { if generation == gen { reading = false } }
        var next = 0
        let answers: [(String, [Revision]?)] = await withTaskGroup(of: (String, [Revision]?).self) { group in
            func add() {
                guard next < slice.count else { return }
                let row = slice[next]; next += 1
                let vault = row.vaultId, id = row.id
                group.addTask(priority: .userInitiated) {
                    let revs = (try? s.itemHistory(vaultId: vault, itemId: id)).flatMap { try? Decode.revisions($0) }
                    return (id, revs)
                }
            }
            for _ in 0..<limit { add() }
            var out: [(String, [Revision]?)] = []
            while let answer = await group.next() {
                out.append(answer)
                add()
            }
            return out
        }
        guard generation == gen, app.session === s, app.stage == .unlocked else { return }
        for (id, revs) in answers {
            if let revs, let row = slice.first(where: { $0.id == id }) {
                read[id] = Self.lines(for: row, revs: revs)
            } else {
                failed = true
            }
        }
        asked = through
        publish()
    }

    /// The lines of one item as today: the current copy first when history does not hold it, then past revisions.
    nonisolated static func lines(for row: VaultItem, revs: [Revision]) -> [ActivityEntry] {
        let head: [(Int64, PassItem)] = revs.first?.item == row.item ? [] : [(row.item.updated, row.item)]
        let chain: [(Int64, PassItem)] = head + revs.map { ($0.createdAt, $0.item) }
        var out: [ActivityEntry] = []
        for (i, c) in chain.enumerated() {
            let prev = i + 1 < chain.count ? chain[i + 1].1 : nil
            out.append(ActivityEntry(id: "\(row.id)-\(i)", itemId: row.id, title: c.1.title,
                                     kind: prev == nil ? "created" : "edited",
                                     detail: describe(c.1, prev), at: prev == nil ? c.1.created : c.0))
        }
        return out
    }

    /// No gaps: only lines not older than the newest change of the first item not asked yet; once all were asked, all lines.
    /// Newest first, one line per item and two-second window.
    nonisolated static func shown(order: [(id: String, updated: Int64)], asked: Int, lines: [ActivityEntry]) -> [ActivityEntry] {
        let floor: Int64? = asked < order.count ? order[asked].updated : nil
        var seen = Set<String>()
        return lines
            .filter { floor == nil || $0.at >= floor! }
            .sorted { $0.at > $1.at }
            .filter { seen.insert("\($0.itemId)-\($0.at / 2000)").inserted }
    }

    nonisolated static func describe(_ new: PassItem, _ old: PassItem?) -> String {
        guard let old else {
            return String(localized: "Added \(new.typeLabel.lowercased())", comment: "Activity: an item was made; the value is its type, such as login")
        }
        // Field names are the item's own data; the four fixed parts are words of the app.
        var changed: [String] = []
        if new.title != old.title { changed.append(String(localized: "title", comment: "Activity: the part of an item that changed")) }
        let names = Set(new.allFields.map(\.name)).union(old.allFields.map(\.name))
        for n in names.sorted() where Self.value(new, n) != Self.value(old, n) { changed.append(n) }
        if new.urls != old.urls { changed.append(String(localized: "website", comment: "Activity: the part of an item that changed")) }
        if new.notes != old.notes { changed.append(String(localized: "notes", comment: "Activity: the part of an item that changed")) }
        if new.totp != old.totp { changed.append(String(localized: "one-time code", comment: "Activity: the part of an item that changed")) }
        if changed.isEmpty { return String(localized: "Edited", comment: "Activity: an item changed, no part named") }
        return String(localized: "Changed \(changed.formatted(.list(type: .and, width: .narrow)))",
                      comment: "Activity: the value is the list of parts that changed, such as title, notes")
    }

    /// The first value with this name among the item's own fields and those of its named groups.
    nonisolated private static func value(_ item: PassItem, _ name: String) -> String? {
        item.allFields.first { $0.name.caseInsensitiveCompare(name) == .orderedSame }?.value
    }
}

/// PI-14: one request an agent made and how it ended. Public fields only: the item's title, the field's name, the
/// tool and device that asked, the time and the outcome. Never a value.
struct AgentRequest: Identifiable {
    enum Outcome: String {
        case released = "Released", timedOut = "Timed out", denied = "Denied", notDelivered = "Not delivered"
        /// The badge text. The raw value stays the English key.
        var label: LocalizedStringResource {
            switch self {
            case .released: "Released"
            case .timedOut: "Timed out"
            case .denied: "Denied"
            case .notDelivered: "Not delivered"
            }
        }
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
    @ObservedObject private var backup = BackupEngine.shared
    @State private var chip = "All"
    @ScaledMetric(relativeTo: .title2) private var emptyTile: CGFloat = 52
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The chip's key (filter value and identifier) and the word drawn on it.
    private static let chips: [(key: String, title: LocalizedStringResource)] = [
        ("All", "All"), ("Released", "Released"), ("Denied", "Denied"), ("Failed", "Failed")]

    /// Day header dates. English keeps the frames' order ("2 Nov", "Fri 30 Oct"); other languages use their own.
    private static func dayFormatter(_ fixed: String, template: String) -> DateFormatter {
        let f = DateFormatter()
        if Locale.current.language.languageCode == .english { f.dateFormat = fixed } else { f.setLocalizedDateFormatFromTemplate(template) }
        return f
    }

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
        let short = Self.dayFormatter("d MMM", template: "dMMM")
        let long = Self.dayFormatter("EEE d MMM", template: "EEEdMMM")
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
            let label = back == 0 ? String(localized: "Today, \(short.string(from: d))", comment: "Activity day header; the value is a date such as 2 Nov")
                : back == 1 ? String(localized: "Yesterday, \(short.string(from: d))", comment: "Activity day header; the value is a date such as 1 Nov")
                : long.string(from: d)
            return (label, buckets[d] ?? [])
        }
    }
    private var days: [(String, [ActivityEntry])] {
        let cal = Calendar.current
        let f = Self.dayFormatter("EEE, d MMM", template: "EEEdMMM")
        let short = Self.dayFormatter("d MMM", template: "dMMM")
        var order: [Date] = []
        var buckets: [Date: [ActivityEntry]] = [:]
        for e in shown {
            let d = cal.startOfDay(for: Date(timeIntervalSince1970: Double(e.at) / 1000))
            if buckets[d] == nil { order.append(d) }
            buckets[d, default: []].append(e)
        }
        return order.map { d in
            let label = cal.isDateInToday(d) ? String(localized: "Today, \(short.string(from: d))", comment: "Activity day header; the value is a date such as 2 Nov")
                : cal.isDateInYesterday(d) ? String(localized: "Yesterday, \(short.string(from: d))", comment: "Activity day header; the value is a date such as 1 Nov")
                : f.string(from: d)
            return (label, buckets[d] ?? [])
        }
    }

    var body: some View {
        if app.localUnlocked { localBody } else { accountBody }
    }

    /// PI-O07: a local vault has no feed; the Offline pill and the needs-sync card under the large title.
    private var localBody: some View {
        // The pill beside its line as PI-O07 draws it; one under the other at the accessibility sizes.
        let line = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.sm)) : AnyLayout(HStackLayout(spacing: Space.sm))
        return VStack(spacing: 0) {
            line {
                OfflinePill()
                Text(BackupCopy.placeNow(backup)).font(.body).foregroundStyle(t.textSecondary)
                    .accessibilityIdentifier("local-only-label")
                if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, Space.lg).padding(.top, Space.sm)
            NeedsSyncCard(area: "Activity", title: "Activity needs sync", icon: "waveform.path.ecg",
                          message: "Activity across your devices needs a Beebeeb account. Your vault stays encrypted; we still can't read it.", largeTitle: true)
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
                Text("What was added and changed in this vault.").font(.body).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("activity-subtitle")
                if agents != nil {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.sm) {
                        ForEach(Self.chips, id: \.key) { c in
                            Button { chip = c.key } label: {
                                Text(c.title).font(.subheadline.weight(.semibold))
                                    .foregroundStyle(chip == c.key ? t.surface : t.textSecondary)
                                    .padding(.horizontal, 14).padding(.vertical, 7)
                                    .background(chip == c.key ? t.text : t.badge, in: Capsule())
                                    // The chip is drawn 34 pt high; its tap area is 44 pt.
                                    .frame(minHeight: 44).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                                .accessibilityAddTraits(chip == c.key ? .isSelected : [])
                                .accessibilityIdentifier("activity-chip-\(c.key)")
                        }
                    }
                }
                // Takes back what the taller tap area adds, so the chips sit where PI-14 draws them.
                .padding(.vertical, -5)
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
                                    Text("Nothing here yet").font(.title2.weight(.bold))
                                }
                            } description: {
                                Text("When you add or change an item, you see it here.")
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
                Section {
                    ForEach(rows) { e in
                        row(e).accessibilityElement(children: .combine).accessibilityIdentifier("activity-row-\(e.title)")
                            .listRowBackground(t.card)
                    }
                } header: { Text(verbatim: label).textCase(.uppercase).sectionText() }
            }
            ForEach(agentDays, id: \.0) { label, rows in
                Section {
                    ForEach(rows) { r in
                        agentRow(r).accessibilityElement(children: .combine)
                            .accessibilityIdentifier("activity-row-\(r.title)")
                            .listRowBackground(t.card)
                    }
                } header: { Text(verbatim: label).textCase(.uppercase).sectionText() }
            }
            if agents == nil && model.more {
                Section {
                    if model.reading {
                        ProgressView().frame(maxWidth: .infinity)
                            .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                    } else {
                        Button {
                            Task { await model.older(app: app) }
                        } label: {
                            Text("Show older changes").font(.body.weight(.semibold)).frame(maxWidth: .infinity, minHeight: 44)
                        }
                        .buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("activity-older")
                            .listRowBackground(t.card)
                    }
                }
            }
            if agents == nil && model.failed {
                Section {
                    HStack(spacing: Space.md) {
                        Text("Some changes couldn't be read.").font(.subheadline).foregroundStyle(t.textSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: Space.sm)
                        Button {
                            Task { await model.load(app: app) }
                        } label: {
                            Text("Try again").font(.subheadline.weight(.semibold)).frame(minHeight: 44)
                        }
                        .buttonStyle(.plain).foregroundStyle(t.text).accessibilityIdentifier("activity-retry")
                    }
                    .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
            }
        }
        // PI-14: the grouped page colour behind the cards, so the day groups read as cards in light mode too.
        .listStyle(.insetGrouped).scrollContentBackground(.hidden).background(t.bg).bbColumn(680)
      }
        .navigationTitle("Activity").navigationBarTitleDisplayMode(.large).toolbarVisibility(.visible, for: .navigationBar)
        // Reloads when the vault or its item list changes (a vault switch in Settings), not only on first show.
        .task(id: ["\(String(describing: app.selected?.id))"] + app.items.map { "\($0.id)" }) { await model.load(app: app) }
        .refreshable { await model.load(app: app) }
    }

    private func row(_ e: ActivityEntry) -> some View {
        let created = e.kind == "created"
        let big = typeSize.isAccessibilitySize
        let badge = (created ? Text("Added", comment: "Activity badge: the item was made") : Text("Edited", comment: "Activity badge: the item was changed"))
            .font(.caption.weight(.semibold))
            .padding(.horizontal, 10).padding(.vertical, 4)
            .background(created ? t.greenTint : t.badge, in: Capsule())
            .foregroundStyle(created ? t.greenText : t.textSecondary)
        return HStack(spacing: Space.md) {
            IconTile(systemName: created ? "plus" : "pencil")
            VStack(alignment: .leading, spacing: big ? 6 : 2) {
                Text(verbatim: e.title).font(.body.weight(.medium)).lineLimit(big ? nil : 1)
                Text(verbatim: "\(e.detail) · \(time(e.at))").font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(big ? nil : 1)
                // At the accessibility sizes the badge moves under the text, so both lines wrap in full.
                if big { badge }
            }
            Spacer(minLength: Space.sm)
            if !big { badge }
        }
    }
    /// PI-14: status tile, the item's title with the field's name in mono, "<tool> on <device> · time", and the
    /// outcome badge. Released is green, Not delivered red, Timed out and Denied neutral.
    private func agentRow(_ r: AgentRequest) -> some View {
        let tone: Color? = r.outcome == .released ? t.greenText : r.outcome == .notDelivered ? t.red : nil
        let big = typeSize.isAccessibilitySize
        let badge = Text(r.outcome.label).font(.caption.weight(.semibold)).lineLimit(1).fixedSize()
            .padding(.horizontal, 10).padding(.vertical, 4)
            .background((r.outcome == .released ? t.greenTint : r.outcome == .notDelivered ? t.redTint : t.badge), in: Capsule())
            .foregroundStyle(r.outcome == .notDelivered ? t.redText : tone ?? t.text)
        return HStack(spacing: Space.md) {
            IconTile(systemName: r.outcome.symbol, tint: tone ?? t.text, fill: tone?.opacity(0.15))
            VStack(alignment: .leading, spacing: big ? 6 : 2) {
                Text("\(Text(verbatim: r.title).font(.body.weight(.medium))) \(Text(verbatim: r.field).font(.caption.monospaced()).foregroundStyle(t.textSecondary))")
                    .lineLimit(big ? nil : 1)
                Text(verbatim: "\(r.requester) · \(time(Int64(r.at.timeIntervalSince1970 * 1000)))").font(.subheadline)
                    .foregroundStyle(t.textSecondary).lineLimit(big ? nil : 1)
                // At the accessibility sizes the badge moves under the text, so both lines wrap in full.
                if big { badge }
            }
            // The badge keeps its width; the two lines take the rest, so the time is cut only beside a wide badge.
            .frame(maxWidth: .infinity, alignment: .leading)
            if !big { badge }
        }
    }
    private func time(_ ms: Int64) -> String {
        let f = DateFormatter(); f.dateFormat = "HH:mm:ss"
        return f.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }
}
