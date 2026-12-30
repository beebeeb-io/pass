import BeebeebWide
import SwiftUI

/// Emergency access (PI-24, PI-24b, PI-L08..L10b): trusted contacts, people who trust you, the invite, the safety-number
/// compare before the confirm, the request, the owner's allow or deny, and the released vault, read-only.
/// Every call goes through core's `emergency_*` exports; nothing here seals, opens or stores a key.

// MARK: model

/// One grant from core's `emergency_list` (`mine` = this account is the owner of the vault).
struct EmergencyGrant: Decodable, Identifiable, Hashable {
    let id: String
    let email: String
    let mine: Bool
    let waitDays: Int
    /// "invited" | "accepted" | "active" | "requested" | "released".
    let status: String
    let requestedAt: Int64?
    let releaseAt: Int64?
    let mailPending: Bool
    /// Own grants: whether the owner included one-time codes; nil when that is not known.
    let codes: Bool?
    /// `codes` is not known because travel mode is on.
    let travel: Bool

    enum CodingKeys: String, CodingKey {
        case id, email, mine, status, codes, travel
        case waitDays = "wait_days", requestedAt = "requested_at", releaseAt = "release_at", mailPending = "mail_pending"
    }
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        email = try c.decodeIfPresent(String.self, forKey: .email) ?? ""
        mine = try c.decodeIfPresent(Bool.self, forKey: .mine) ?? false
        waitDays = try c.decodeIfPresent(Int.self, forKey: .waitDays) ?? 0
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? ""
        requestedAt = try c.decodeIfPresent(Int64.self, forKey: .requestedAt)
        releaseAt = try c.decodeIfPresent(Int64.self, forKey: .releaseAt)
        mailPending = try c.decodeIfPresent(Bool.self, forKey: .mailPending) ?? false
        codes = try c.decodeIfPresent(Bool.self, forKey: .codes)
        travel = try c.decodeIfPresent(Bool.self, forKey: .travel) ?? false
    }

    var requested: Date? { requestedAt.map { Date(timeIntervalSince1970: Double($0) / 1000) } }
    var release: Date? { releaseAt.map { Date(timeIntervalSince1970: Double($0) / 1000) } }
    /// Whole days until the wait ends, never under 1 while it runs.
    func daysLeft(now: Date = Date()) -> Int? {
        guard let release else { return nil }
        return max(1, Int((release.timeIntervalSince(now) / 86_400).rounded(.up)))
    }
    /// How much of the wait is over, 0...1.
    func waited(now: Date = Date()) -> Double {
        guard let release, waitDays > 0 else { return 0 }
        let total = Double(waitDays) * 86_400
        return min(1, max(0, 1 - release.timeIntervalSince(now) / total))
    }
}

/// A vault opened through a released grant. Lives only in the view that opened it.
struct EmergencyVault: Identifiable, Hashable {
    let id: String
    let name: String
    let items: [VaultItem]
    /// Ids of the items whose one-time code the owner has not included.
    var held: Set<String> = []
    /// Ids of the logins for Beebeeb itself: they come without a password and codes.
    var account: Set<String> = []
}

private struct OpenedVault: Decodable {
    struct Entry: Decodable {
        let id: String
        let item: PassItem
        init(from d: Decoder) throws {
            var c = try d.unkeyedContainer()
            id = try c.decode(String.self)
            item = try c.decode(PassItem.self)
        }
    }
    let vaultId: String
    let name: String
    let items: [Entry]
    let held: [String]?
    let account: [String]?
    enum CodingKeys: String, CodingKey { case vaultId = "vault_id", name, items, held, account }
}

enum EmergencyOutcome {
    case done
    case compare(CompareInfo)
    case failed(String)
}

@MainActor
final class EmergencyModel: ObservableObject {
    @Published var grants: [EmergencyGrant] = []
    @Published var loaded = false
    @Published var error: String?
    @Published var notice: InviteNotice?
    /// `kept` + grant id -> the address typed on this device, a copy of what KeyStore holds. The server hides the address
    /// of a pending invite, so it is kept where the addresses of vault invites are, until sign-out.
    @Published private var typed: [String: String] = [:]
    private static let kept = "emergency:"

    /// Keeps or drops the address of one grant. The other keys in the store belong to vault invites and stay.
    private static func keep(_ id: String, _ address: String?) {
        let store = KeyStore(), before = store.sentTo
        var now = before
        now[kept + id] = address
        if now != before { store.saveSentTo(now) }
    }

    var granted: [EmergencyGrant] { grants.filter(\.mine) }
    var received: [EmergencyGrant] { grants.filter { !$0.mine } }
    func grant(_ id: String) -> EmergencyGrant? { grants.first { $0.id == id } }

    /// The other person as shown: their address, or a plain label while the server keeps it back.
    func who(_ g: EmergencyGrant) -> String {
        if !g.email.isEmpty { return g.email }
        return typed[Self.kept + g.id] ?? String(localized: "Invited contact")
    }
    /// Their address, nil while it is not known here.
    func address(_ g: EmergencyGrant) -> String? { g.email.isEmpty ? typed[Self.kept + g.id] : g.email }

    nonisolated static func raw(_ e: Error) -> String {
        switch e {
        case PassFfiError.Failed(let m): return m
        case FetchError.Network(let m): return m
        default: return "\(e)"
        }
    }

    private func list(_ s: PassSession) async -> Result<[EmergencyGrant], Error> {
        await Task.detached {
            Result { try JSONDecoder().decode([EmergencyGrant].self, from: Data(try s.emergencyList().utf8)) }
        }.value
    }

    func refresh(app: AppModel) async {
        let s = app.session
        // Only what was kept before the read may go: an invite sent meanwhile is not in this list yet.
        let before = KeyStore().sentTo.keys.filter { $0.hasPrefix(Self.kept) }.map { String($0.dropFirst(Self.kept.count)) }
        switch await list(s) {
        case .success(let l):
            grants = l; error = nil
            if app.session === s {
                let hidden = Set(l.filter { $0.email.isEmpty }.map(\.id))
                for id in before where !hidden.contains(id) { Self.keep(id, nil) }
            }
        case .failure(let e): error = Self.sentence(e)
        }
        typed = KeyStore().sentTo
        loaded = true
    }

    func invite(app: AppModel, email: String, waitDays: Int) async -> String? {
        let s = app.session
        if !loaded || error != nil { await refresh(app: app) }   // an unread list would make every old contact look new
        let before = Set(grants.map(\.id))
        let address = email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let err: String? = await Task.detached {
            do { try s.emergencyInvite(email: address, waitDays: UInt32(waitDays)); return nil } catch { return Self.sentence(error) }
        }.value
        if let err { return err }
        await refresh(app: app)
        guard app.session === s else { return nil }   // signed out meanwhile: nothing is kept for the next account
        let new = granted.filter { !before.contains($0.id) && $0.email.isEmpty && typed[Self.kept + $0.id] == nil }
        if new.count == 1 { Self.keep(new[0].id, address) }
        typed = KeyStore().sentTo
        return nil
    }

    /// The safety number for the other person of `g`; the same digits on both sides.
    func safety(app: AppModel, _ g: EmergencyGrant) async -> CompareInfo? {
        let s = app.session, id = g.id
        let j: String? = await Task.detached { try? s.emergencySafety(id: id) }.value
        guard let j, let si = try? Decode.safety(j) else { return nil }
        return CompareInfo(digits: si.digits, keyFp: si.keyFp, userId: nil, changed: false, comparedOn: nil)
    }

    /// The date this device compared this person's key before, if it did.
    func comparedBefore(app: AppModel, _ g: EmergencyGrant) async -> PeerPin? {
        guard !g.email.isEmpty else { return nil }
        let s = app.session
        let j: String? = await Task.detached { try? s.peersList() }.value
        return CompareCodec.pins(j).first { $0.compared && $0.email.caseInsensitiveCompare(g.email) == .orderedSame }
    }

    /// The owner confirms an accepted contact. Core seals only for the key whose fingerprint was compared. When only the
    /// one-time codes could not be included, the contact is confirmed and their page offers to include them.
    func confirm(app: AppModel, _ g: EmergencyGrant, info: CompareInfo, compared: Bool) async -> EmergencyOutcome {
        let s = app.session, id = g.id, email = g.email
        let out: EmergencyOutcome = await Task.detached {
            do {
                if info.changed, compared, let u = info.userId { try s.peerRepin(email: email, userId: u, compared: true, keyFp: info.keyFp) }
                _ = try s.emergencyConfirm(id: id, compared: compared, keyFp: info.keyFp)
                return .done
            } catch {
                if case .compare(let i)? = CompareCodec.outcome(for: Self.raw(error), pin: nil) { return .compare(i) }
                return .failed(Self.sentence(error))
            }
        }.value
        await app.savePeersIfDirty()
        if case .done = out {
            await refresh(app: app)
            if app.session === s { await app.loadVaults() }   // the revision of the vaults' own data moved on
        }
        return out
    }

    private func act(app: AppModel, _ work: @escaping @Sendable (PassSession) throws -> Void) async -> String? {
        let s = app.session
        let err: String? = await Task.detached { do { try work(s); return nil } catch { return Self.sentence(error) } }.value
        await app.savePeersIfDirty()
        await refresh(app: app)
        return err
    }

    func accept(app: AppModel, _ g: EmergencyGrant) async -> String? { let id = g.id; return await act(app: app) { try $0.emergencyAccept(id: id) } }
    func request(app: AppModel, _ g: EmergencyGrant) async -> String? { let id = g.id; return await act(app: app) { try $0.emergencyRequest(id: id) } }
    func decide(app: AppModel, _ g: EmergencyGrant, approve: Bool) async -> String? {
        let id = g.id
        return await act(app: app) { try $0.emergencyDecide(id: id, approve: approve) }
    }

    /// Ends a grant from either side: your contact goes, you decline, or you stop being one. Not found counts as done.
    /// Nil when it is gone, else why not. Without a new list: the page closes first, then `forget` takes it out.
    func remove(app: AppModel, _ g: EmergencyGrant) async -> String? {
        let s = app.session, id = g.id
        return await Task.detached {
            do { try s.emergencyRemove(id: id); return nil } catch {
                let m = Self.sentence(error)
                if m == AppModel.offlineCopy { return String(localized: "Pass couldn't reach Beebeeb. Try again when you're online.") }
                return m == AppModel.calm("") ? AppModel.tryAgainCopy : m   // an answer can get lost: no "nothing was changed"
            }
        }.value
    }

    /// Takes an ended grant out of the lists, whatever the next read says, and reads them again.
    func forget(app: AppModel, _ g: EmergencyGrant) async {
        grants.removeAll { $0.id == g.id }
        Self.keep(g.id, nil)
        await refresh(app: app)
    }

    /// Opens a released grant: the owner's vaults, decrypted on this device, read-only.
    func open(app: AppModel, _ g: EmergencyGrant) async -> Result<[EmergencyVault], Error> {
        let s = app.session, id = g.id
        return await Task.detached {
            Result {
                try JSONDecoder().decode([OpenedVault].self, from: Data(try s.emergencyOpen(id: id).utf8)).map { v in
                    EmergencyVault(id: v.vaultId, name: v.name,
                                   // Without the account entry (Beebeeb Pass): it is not a login to use for the owner.
                                   items: v.items.filter { $0.item.trashed == nil && $0.item.type != "account" }
                                       .map { VaultItem(id: $0.id, vaultId: v.vaultId, item: $0.item) }
                                       .sorted { $0.item.title.localizedCaseInsensitiveCompare($1.item.title) == .orderedAscending },
                                   held: Set(v.held ?? []), account: Set(v.account ?? []))
                }
            }
        }.value
    }
}

// MARK: small parts

private enum EmergencyFormat {
    static func stamp(_ d: Date) -> String { d.formatted(date: .abbreviated, time: .shortened) }
    static func day(_ d: Date) -> String { d.formatted(date: .abbreviated, time: .omitted) }
    static func initials(_ who: String) -> String {
        let name = who.split(separator: "@").first.map(String.init) ?? who
        let parts = name.split(whereSeparator: { ".-_ ".contains($0) }).prefix(2)
        let letters = parts.count == 2 ? parts.compactMap(\.first).map(String.init).joined() : String(name.prefix(2))
        return letters.uppercased()
    }
}

private struct ContactAvatar: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 34
    let who: String
    var large = false
    var body: some View {
        Text(EmergencyFormat.initials(who)).font((large ? Font.subheadline : .caption).weight(.bold)).foregroundStyle(t.text)
            .frame(width: side * (large ? 1.3 : 1), height: side * (large ? 1.3 : 1))
            .background(t.accentTint, in: Circle())
            .accessibilityHidden(true)
    }
}

/// The state pill of a row: Active (green, with its dot), a call to act (amber) or a quiet grey one.
private struct EmergencyPill: View {
    enum Kind { case green, amber, grey }
    @Environment(\.theme) private var t
    let text: String
    let kind: Kind
    var body: some View {
        let c: Color = kind == .green ? t.greenText : kind == .amber ? t.accentDeep : t.textSecondary
        HStack(spacing: 5) {
            if kind == .green { Circle().fill(c).frame(width: 5, height: 5).accessibilityHidden(true) }
            Text(text).font(.caption.weight(.semibold))
        }
        .foregroundStyle(c).padding(.horizontal, 9).padding(.vertical, 4)
        .background(kind == .green ? t.greenTint : kind == .amber ? t.accentTint : t.badge, in: Capsule())
    }
}

private struct GrantRow: View {
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    let grant: EmergencyGrant
    let who: String

    private var line: String {
        switch (grant.mine, grant.status) {
        case (true, "invited"): return String(localized: "Invite sent")
        case (true, "accepted"): return String(localized: "Accepted. Compare to confirm")
        case (true, "requested"): return String(localized: "Asked to open your vault")
        case (true, "released"): return String(localized: "Can open your vault")
        case (false, "invited"): return String(localized: "Invited you as their contact")
        case (false, "accepted"): return String(localized: "Waiting for them to confirm")
        case (false, "requested"): return String(localized: "You asked for access")
        case (false, "released"): return String(localized: "You can open their vault")
        default: return String(localized: "Can view · \(grant.waitDays)-day wait")
        }
    }
    private var pill: (String, EmergencyPill.Kind) {
        switch (grant.mine, grant.status) {
        case (true, "invited"), (false, "accepted"): return (String(localized: "Pending"), .grey)
        case (true, "accepted"): return (String(localized: "To confirm"), .amber)
        case (false, "invited"): return (String(localized: "Invitation"), .amber)
        case (true, "requested"): return (String(localized: "Asked"), .amber)
        case (false, "requested"): return (String(localized: "Waiting"), .grey)
        case (_, "released"): return (String(localized: "Open"), .green)
        default: return (String(localized: "Active"), .green)
        }
    }

    var body: some View {
        let texts = VStack(alignment: .leading, spacing: 2) {
            // The whole address, broken after the @ when it needs a second line; VoiceOver reads it without the mark.
            Text(verbatim: who.replacingOccurrences(of: "@", with: "@\u{200B}")).font(.body.weight(.medium))
                .fixedSize(horizontal: false, vertical: true).accessibilityLabel(Text(verbatim: who))
            Text(line).font(.subheadline).foregroundStyle(t.textSecondary)
        }
        Group {
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 6) { texts; EmergencyPill(text: pill.0, kind: pill.1) }
            } else {
                HStack(spacing: Space.md) {
                    ContactAvatar(who: who)
                    texts
                    Spacer(minLength: 4)
                    EmergencyPill(text: pill.0, kind: pill.1).fixedSize()
                }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }
}

/// The ring of PI-24b: how much of the wait is over, with the days left inside.
private struct WaitRing: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 48
    let fraction: Double
    let days: Int
    var body: some View {
        ZStack {
            Circle().fill(t.card)
            Circle().stroke(t.cardBorder, lineWidth: 4)
            Circle().trim(from: 0, to: max(0.02, fraction)).stroke(t.text, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                .rotationEffect(.degrees(-90))
            Text("\(days)d").font(.caption.weight(.bold)).monospacedDigit().foregroundStyle(t.text)
                .minimumScaleFactor(0.7).lineLimit(1).padding(6)
        }
        .frame(width: side, height: side).accessibilityHidden(true)
    }
}

// MARK: PI-24 list

struct EmergencyAccessView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @StateObject private var model = EmergencyModel()
    @State private var adding = false

    var body: some View {
        if app.localUnlocked {
            NeedsSyncCard(area: "Emergency access", title: "Emergency access needs sync", icon: "person.badge.key",
                          message: "Emergency contacts are kept in a Beebeeb account. Your vault stays encrypted; we still can't read it.")
        } else {
            accountBody
        }
    }

    private var accountBody: some View {
        List {
            Section {
                VStack(spacing: Space.md) {
                    InviteBanner(kind: .warn, title: String(localized: "Someone you trust, if you can't"),
                                 text: String(localized: "A trusted contact can ask to open your vault, including one-time codes. They wait out the delay you choose, and you can deny it. It is encrypted for them, not recovered by Beebeeb."),
                                 id: "emergency-intro")
                    if let n = model.notice, model.error == nil { InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id) }
                    if let e = model.error {
                        InviteBanner(kind: .err, title: String(localized: "Couldn't load emergency access"), text: e, id: "emergency-error")
                    }
                }
            }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()).listRowSeparator(.hidden)

            Section {
                if !model.loaded {
                    ProgressView().frame(maxWidth: .infinity).accessibilityIdentifier("emergency-loading")
                } else if model.granted.isEmpty, model.error == nil {
                    Text("No trusted contacts yet").foregroundStyle(t.textSecondary).accessibilityIdentifier("emergency-empty")
                }
                ForEach(model.granted) { g in link(g) }
            } header: { Text("Trusted contacts").sectionText() }

            Section {
                if app.mayWrite {
                    GlassButton(title: String(localized: "Add a trusted contact"), systemImage: "plus", id: "emergency-add") { model.notice = nil; adding = true }.tint(t.text)
                }
            } footer: {
                Text("You choose how long they wait. Beebeeb can't open your vault for you or for them.")
                    .font(.footnote).foregroundStyle(t.textSecondary).padding(.top, 6)
            }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()).listRowSeparator(.hidden)

            if !model.received.isEmpty {
                Section {
                    ForEach(model.received) { g in link(g) }
                } header: { Text("People who trust you").sectionText() }
            }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Emergency access").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("emergency-access-screen")
        .refreshable { await model.refresh(app: app) }
        .task { await model.refresh(app: app) }
        .bbSheet(isPresented: $adding) { AddContactSheet(model: model).bbSheetSize() }
    }

    private func link(_ g: EmergencyGrant) -> some View {
        BBLink { EmergencyGrantView(model: model, grantId: g.id) } label: { GrantRow(grant: g, who: model.who(g)) }
            .accessibilityIdentifier("emergency-row-\(g.mine ? "mine" : "theirs")-\(g.status)")
    }
}

// MARK: PI-L08 add a contact

private struct AddContactSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var model: EmergencyModel
    @State private var email = ""
    @State private var wait = 7
    @State private var working = false
    @State private var error: String?

    private var valid: Bool {
        let e = email.trimmingCharacters(in: .whitespaces)
        return e.contains("@") && !e.contains(" ") && e.count >= 3
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    BBField(label: String(localized: "Beebeeb address"), icon: "envelope", text: $email, id: "emergency-email",
                            onSubmit: {}) { EmptyView() }
                        .keyboardType(.emailAddress).textContentType(.emailAddress)
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Wait before access opens").font(.body).padding(.leading, 4)
                        Picker("Wait before access opens", selection: $wait) {
                            Text("1 day").tag(1)
                            Text("3 days").tag(3)
                            Text("7 days").tag(7)
                            Text("14 days").tag(14)
                        }.pickerStyle(.segmented).accessibilityIdentifier("emergency-wait")
                    }
                    InviteBanner(kind: .info, title: String(localized: "They get an invite"),
                                 text: String(localized: "They need a Beebeeb account with Pass. Once they accept, you compare a safety number with them and confirm. After that they can ask to open your vault, including one-time codes, and you can deny it until the wait is over."),
                                 id: "emergency-add-note")
                    ErrorLine(text: error)
                    PrimaryButton(title: String(localized: "Send invite"), busy: working, id: "emergency-send") { Task { await send() } }
                        .disabled(!valid)
                }
                .padding(.horizontal, Space.lg).padding(.vertical, Space.md)
            }
            .background(t.bg)
            .navigationTitle("Add a trusted contact").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.accessibilityIdentifier("emergency-add-cancel") } }
        }
        .presentationDetents([.large]).bbSheet(t).bbSheetSize()
        .interactiveDismissDisabled(working)
    }

    private func send() async {
        working = true; error = nil; defer { working = false }
        let address = email.trimmingCharacters(in: .whitespaces)
        if let e = await model.invite(app: app, email: address, waitDays: wait) { error = e; return }
        model.notice = InviteNotice(kind: .ok, title: String(localized: "Invite sent"),
                                    text: String(localized: "If \(address) has a Beebeeb account, they find it in Pass under Settings, Emergency access."),
                                    id: "emergency-notice")
        dismiss()
    }
}

// MARK: PI-24b, PI-L09, PI-L09b, PI-L10, PI-L10b one grant

struct EmergencyGrantView: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    @ObservedObject var model: EmergencyModel
    let grantId: String

    @State private var info: CompareInfo?
    @State private var infoFailed = false
    @State private var phase: ComparePhase = .ask
    @State private var verified: Date??
    @State private var working: String?
    @State private var error: String?
    /// What failed, for the actions that say so by name.
    @State private var errorTitle: String?
    /// The question before a contact goes, or before you stop being one.
    @State private var ending = false
    /// The grant that was just ended: the page keeps showing it until it is closed.
    @State private var ended: EmergencyGrant?
    @State private var onScreen = false
    @State private var denied: Date?
    @State private var wasOpen = false
    @State private var allowed: Date?
    @State private var asking = false
    @State private var revoking = false
    /// What the last change of the one-time codes did.
    @State private var codesSaid: String?
    @State private var vaults: [EmergencyVault]?
    @State private var openError: String?
    /// The newest opening of the vaults; the answer of an earlier one is dropped.
    @State private var opening = 0
    @State private var showVault = false
    @State private var gate: IdentityRequest?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                if let g = model.grant(grantId) ?? ended {
                    if let denied { deniedBody(g, at: denied) } else if g.mine { ownerBody(g) } else { contactBody(g) }
                    if let error { InviteBanner(kind: .err, title: errorTitle ?? String(localized: "That didn't work"), text: error, id: "emergency-action-error") }
                    if g.mine || g.status != "invited" { endButton(g) }
                } else {
                    InviteBanner(kind: .info, title: String(localized: "This contact is gone"),
                                 text: String(localized: "It was removed, or the invite was withdrawn."), id: "emergency-gone")
                }
            }
            .padding(.horizontal, Space.lg).padding(.vertical, Space.md)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .bbColumn()
        .background(t.bg)
        .navigationTitle("Emergency access").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("emergency-grant-screen")
        .identityGate($gate)
        .refreshable { await reload() }
        .onAppear { onScreen = true }
        .onDisappear { onScreen = false }
        .navigationDestination(isPresented: $showVault) {
            if let g = model.grant(grantId) { EmergencyVaultView(owner: model.who(g), vaults: vaults ?? []) }
        }
        .task(id: model.grant(grantId)?.status) { await load() }
    }

    // MARK: parts

    private func heading(_ g: EmergencyGrant, _ title: String, _ sub: String?) -> some View {
        HStack(alignment: .top, spacing: Space.md) {
            ContactAvatar(who: model.who(g), large: true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline).fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("emergency-heading")
                if let sub { Text(sub).font(.subheadline.monospaced()).foregroundStyle(t.textSecondary) }
            }
            Spacer(minLength: 0)
        }
    }

    private func ringLine(_ g: EmergencyGrant, _ text: String) -> some View {
        HStack(spacing: Space.md) {
            if let d = g.daysLeft() { WaitRing(fraction: g.waited(), days: d) }
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }.accessibilityElement(children: .combine)
    }

    /// "Access opens in 5 days" and the date line under it, or the note that the wait has not started.
    private func waitBanner(_ g: EmergencyGrant, text: (String) -> String) -> some View {
        Group {
            if let d = g.daysLeft(), let r = g.release {
                InviteBanner(kind: .info, icon: "clock",
                             title: String(AttributedString(localized: "Access opens in ^[\(d) day](inflect: true)").characters),
                             text: text(EmergencyFormat.day(r)), id: "emergency-wait-banner")
            } else {
                InviteBanner(kind: .info, icon: "clock", title: String(localized: "The wait hasn't started yet"),
                             text: String(localized: "Pass is still sending the request email. The \(g.waitDays)-day wait starts when it is delivered."),
                             id: "emergency-wait-banner")
            }
        }
    }

    /// PI-50, PI-51e: the quiet red button at the end of the page, in every state and on every plan, with its question.
    private func endButton(_ g: EmergencyGrant) -> some View {
        let words = g.mine ? String(localized: "Remove contact") : String(localized: "Stop being a contact")
        let busy = working == "end"
        return Button(role: .destructive) { ending = true } label: {
            HStack(spacing: 8) {
                if busy { ProgressView() }
                Text(words).font(.body.weight(.medium)).multilineTextAlignment(.center)
            }.redWords().frame(maxWidth: .infinity, minHeight: 48).contentShape(Rectangle())
        }
        .buttonStyle(.plain).disabled(working != nil).padding(.top, 4)
        .accessibilityLabel(words).accessibilityIdentifier("emergency-end")
        .alert(Text(verbatim: endQuestion(g)), isPresented: $ending) {
            Button(words, role: .destructive) { Task { await end(g) } }.accessibilityIdentifier("emergency-end-confirm")
            Button("Cancel", role: .cancel) {}
        } message: {
            if g.mine { Text("They will no longer be able to ask for access to your vault. You can invite them again later.") }
            else { Text("You can no longer ask for access to their vault.") }
        }
    }

    private func endQuestion(_ g: EmergencyGrant) -> String {
        guard g.mine else { return String(localized: "Stop being a trusted contact for \(other(g))?", comment: "The value is an email address") }
        return model.address(g).map { String(localized: "Remove \($0)?", comment: "The value is an email address") } ?? String(localized: "Remove this contact?")
    }

    /// A person who trusts you, inside a sentence.
    private func other(_ g: EmergencyGrant) -> String {
        model.address(g) ?? String(localized: "this person", comment: "Stands in for an email address that is not known, inside a sentence")
    }

    // MARK: owner side

    @ViewBuilder private func ownerBody(_ g: EmergencyGrant) -> some View {
        let who = model.who(g)
        switch g.status {
        case "invited":
            heading(g, String(localized: "\(who) hasn't accepted yet"), nil)
            InviteBanner(kind: .info, title: String(localized: "Invite sent"),
                         text: String(localized: "They accept it in Pass under Settings, Emergency access. Then you compare a safety number and confirm."),
                         id: "emergency-state")
        case "accepted":
            heading(g, String(localized: "\(who) accepted your invite"), nil)
            if app.mayWrite {
                compareSection(g)
                InviteBanner(kind: .info, title: String(localized: "Confirm seals your vault key for them"),
                             text: String(localized: "They can ask for access after that, including one-time codes. It opens only after the \(g.waitDays)-day wait, or when you allow it. Your 12 words are not part of it. Beebeeb can't read it."),
                             id: "emergency-state")
                PrimaryButton(title: String(localized: "Confirm"), busy: working == "confirm", id: "emergency-confirm") { Task { await confirm(g) } }
                    .disabled(!canConfirm)
            } else {
                InviteBanner(kind: .info, title: EmergencyModel.noPlanCopy, text: "", id: "emergency-no-plan")
            }
        case "requested":
            heading(g, String(localized: "\(who) asked for emergency access"),
                    g.requested.map { String(localized: "Asked \(EmergencyFormat.stamp($0))") })
            waitBanner(g) { String(localized: "On \($0), unless you deny it. You can allow it sooner, or deny it at any time.") }
            ringLine(g, String(localized: "\(g.waitDays)-day wait you set for them. Pass emails you when they ask and again before it ends."))
            PrimaryButton(title: String(localized: "Deny the request"), busy: working == "deny", id: "emergency-deny") { Task { await decide(g, approve: false) } }
                .disabled(working != nil)
            GlassButton(title: String(localized: "Allow now"), id: "emergency-allow") {
                // Allowing releases the vault to the contact at once: biometrics (no passcode) or the password first.
                gate = .destructive("reauth-emergency", title: String(localized: "Allow emergency access"),
                                    reason: String(localized: "Allow emergency access")) { _ in await decide(g, approve: true) }
            }
                .tint(t.text).disabled(working != nil)
            codesPart(g)
        case "released":
            heading(g, String(localized: "\(who) can open your vault"),
                    allowed.map { String(localized: "Allowed \(EmergencyFormat.stamp($0))") })
            InviteBanner(kind: .ok, title: String(localized: "Access is open"),
                         text: String(localized: "They can view your vault now, read-only."), id: "emergency-state")
            PrimaryButton(title: String(localized: "Revoke access"), busy: working == "deny", danger: true, id: "emergency-revoke") { revoking = true }
                .disabled(working != nil)
                .confirmationDialog(Text("Revoke \(who)'s access?"), isPresented: $revoking, titleVisibility: .visible) {
                    Button("Revoke access", role: .destructive) { Task { await decide(g, approve: false) } }
                        .accessibilityIdentifier("emergency-revoke-confirm")
                    Button("Cancel", role: .cancel) {}
                } message: { Text("They can no longer open your vault. They stay your trusted contact and can ask again.") }
            codesPart(g)
        default:
            heading(g, String(localized: "\(who) is your trusted contact"), nil)
            InviteBanner(kind: .ok, icon: "checkmark.shield", title: String(localized: "Nothing is open"),
                         text: String(localized: "They can ask to open your vault. You get an email at once, and you can deny it during the \(g.waitDays)-day wait."),
                         id: "emergency-state")
            codesPart(g)
        }
    }

    /// Whether the contact gets one-time codes, with the button to change it, and what the last change did.
    @ViewBuilder private func codesPart(_ g: EmergencyGrant) -> some View {
        EmergencyCodesCard(who: model.who(g), codes: g.codes, travel: g.travel, mayWrite: app.mayWrite, busy: working == "codes", off: working != nil) { allow in
            Task { await setCodes(g, allow: allow) }
        }
        if let codesSaid { InviteBanner(kind: .ok, title: codesSaid, text: "", id: "emergency-codes-said") }
    }

    private var canConfirm: Bool { info != nil && working == nil && (phase == .matched || (verified != nil && phase != .mismatch)) }

    @ViewBuilder private func compareSection(_ g: EmergencyGrant) -> some View {
        if let info {
            if verified != nil, phase == .ask, !info.changed {
                VerifiedCard(email: model.who(g), date: verified.flatMap { $0 })
            } else {
                CompareCard(info: info, email: model.who(g), phase: phase,
                            onMatch: { phase = .matched }, onMismatch: { phase = .mismatch },
                            onUndo: { phase = .ask }, onAgain: { phase = .ask })
            }
        } else if infoFailed {
            InviteBanner(kind: .err, title: String(localized: "Couldn't load their safety number"),
                         text: String(localized: "Pass couldn't reach Beebeeb. Nothing was shared. Try again when you're online."), id: "safety-error")
            GlassButton(title: String(localized: "Try again"), id: "safety-retry") { Task { await load() } }.tint(t.text)
        } else {
            ProgressView().frame(maxWidth: .infinity).padding(.vertical, 30)
        }
    }

    private func deniedBody(_ g: EmergencyGrant, at: Date) -> some View {
        Group {
            if wasOpen {
                heading(g, String(localized: "You revoked \(model.who(g))'s access"), String(localized: "Revoked \(EmergencyFormat.stamp(at))"))
                InviteBanner(kind: .info, title: String(localized: "Access is closed"),
                             text: String(localized: "They can no longer open your vault. They stay your trusted contact and can ask again."), id: "emergency-state")
            } else {
                heading(g, String(localized: "You denied \(model.who(g))'s request"), String(localized: "Denied \(EmergencyFormat.stamp(at))"))
                InviteBanner(kind: .info, title: String(localized: "Nothing was opened"),
                             text: String(localized: "They stay your trusted contact and can ask again."), id: "emergency-state")
            }
            PrimaryButton(title: String(localized: "Done"), id: "emergency-done") { dismiss() }
        }
    }

    // MARK: contact side

    @ViewBuilder private func contactBody(_ g: EmergencyGrant) -> some View {
        let who = model.who(g)
        switch g.status {
        case "invited":
            heading(g, String(localized: "\(who) wants you as their emergency contact"), nil)
            InviteBanner(kind: .info, title: String(localized: "If you accept"),
                         text: String(localized: "You can ask to open their vault when they can't. They can deny it during the \(g.waitDays)-day wait. You only ever read it."),
                         id: "emergency-state")
            if !app.mayWrite { InviteBanner(kind: .info, title: EmergencyModel.noPlanCopy, text: "", id: "emergency-no-plan") }
            // Side by side; one above the other at the accessibility sizes. Declining works on every plan.
            let pair = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
            pair {
                QuietButton(title: String(localized: "Decline"), id: "emergency-decline") { Task { await end(g) } }
                    .overlay(alignment: .leading) { if working == "end" { ProgressView().padding(.leading, 16) } }
                    .disabled(working != nil)
                if app.mayWrite {
                    PrimaryButton(title: String(localized: "Accept"), busy: working == "accept", id: "emergency-accept") { Task { await run("accept") { await model.accept(app: app, g) } } }
                        .disabled(working != nil)
                }
            }
        case "accepted":
            heading(g, String(localized: "Waiting for \(who) to confirm"), nil)
            numberCard()
            InviteBanner(kind: .info, title: String(localized: "Read these out loud when they ask"),
                         text: String(localized: "They compare the groups with theirs before they confirm. Do it in person, or on a call you know is them."),
                         id: "emergency-state")
        case "requested":
            heading(g, String(localized: "You asked for access to \(who)'s vault"),
                    g.requested.map { String(localized: "Asked \(EmergencyFormat.stamp($0))") })
            waitBanner(g) { String(localized: "On \($0), unless they deny it.") }
            ringLine(g, String(localized: "\(g.waitDays)-day wait they set for you. They can allow it sooner."))
        case "released":
            heading(g, String(localized: "You can open \(who)'s vault"), nil)
            InviteBanner(kind: .ok, title: String(localized: "Access is open"),
                         text: String(localized: "Read-only. They can close it again at any time."), id: "emergency-state")
            if let vaults {
                ForEach(vaults) { v in vaultCard(v) }
                PrimaryButton(title: String(localized: "Open the vault"), id: "emergency-open") { showVault = true }
            }
            if let openError {
                InviteBanner(kind: .err, title: String(localized: "Couldn't open the vault"), text: openError, id: "emergency-open-error")
                GlassButton(title: String(localized: "Try again"), id: "emergency-open-retry") { Task { await openVaults(g) } }.tint(t.text)
            } else if vaults == nil {
                ProgressView().frame(maxWidth: .infinity).padding(.vertical, 20).accessibilityIdentifier("emergency-opening")
            }
        default:
            heading(g, String(localized: "You are \(who)'s emergency contact"), nil)
            InviteBanner(kind: .info, title: String(localized: "Ask only in an emergency"),
                         text: String(localized: "They get an email at once. Access opens after the \(g.waitDays)-day wait unless they deny it, and they can allow it sooner."),
                         id: "emergency-state")
            if app.mayWrite {
                PrimaryButton(title: String(localized: "Ask for access"), busy: working == "request", id: "emergency-request") { asking = true }
                    .disabled(working != nil)
                    .confirmationDialog("Ask to open their vault?", isPresented: $asking, titleVisibility: .visible) {
                        Button("Ask for access") { Task { await run("request") { await model.request(app: app, g) } } }
                            .accessibilityIdentifier("emergency-request-confirm")
                        Button("Cancel", role: .cancel) {}
                    } message: { Text("Pass emails them now. They can deny it.") }
            } else {
                InviteBanner(kind: .info, title: EmergencyModel.noPlanCopy, text: "", id: "emergency-no-plan")
            }
        }
    }

    private func numberCard() -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Safety number").font(.footnote).foregroundStyle(t.textSecondary)
            if let info { FingerprintGroups(groups: info.groups) }
            else if infoFailed { Text("Pass couldn't load it. Pull down to try again.").font(.subheadline).foregroundStyle(t.textSecondary) }
            else { ProgressView().frame(maxWidth: .infinity) }
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .accessibilityIdentifier("emergency-number")
    }

    private func vaultCard(_ v: EmergencyVault) -> some View {
        HStack(spacing: Space.md) {
            Image(systemName: "lock").foregroundStyle(t.textSecondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(v.name).font(.body)
                Text("^[\(v.items.count) item](inflect: true)").font(.subheadline).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 4)
            EmergencyPill(text: String(localized: "Can view"), kind: .grey)
        }
        .padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .accessibilityElement(children: .combine).accessibilityIdentifier("emergency-vault-card")
    }

    // MARK: actions

    /// Pull to refresh: the grant, then what the page read for it. A new status starts `load` by itself.
    private func reload() async {
        let before = model.grant(grantId)?.status
        await model.refresh(app: app)
        if model.grant(grantId)?.status == before { await load(again: true) }
    }

    /// `again` also opens vaults that are on the page already: the owner may have changed what is part of them.
    private func load(again: Bool = false) async {
        let g = model.grant(grantId)
        if g?.status != "released" { vaults = nil; openError = nil; opening += 1 }
        guard let g else { return }
        error = nil
        if g.status == "accepted", info == nil {
            infoFailed = false
            info = await model.safety(app: app, g)
            infoFailed = info == nil
            if g.mine, let pin = await model.comparedBefore(app: app, g) { verified = .some(pin.date) }
        }
        if !g.mine, g.status == "released", again || vaults == nil { await openVaults(g) }
    }

    private func openVaults(_ g: EmergencyGrant) async {
        openError = nil; opening += 1
        let mine = opening, opened = await model.open(app: app, g)
        guard mine == opening else { return }
        switch opened {
        case .success(let v): vaults = v
        case .failure(let e): openError = EmergencyModel.sentence(e)
        }
    }

    /// A new action takes away what the last one said, also on the list.
    private func start(_ name: String) {
        working = name; error = nil; errorTitle = nil; codesSaid = nil; model.notice = nil
    }

    /// Removes the contact, declines the invite or stops being a contact. Then back to the list, with one line there.
    private func end(_ g: EmergencyGrant) async {
        guard working == nil else { return }
        start("end")
        let who = model.address(g), declined = !g.mine && g.status == "invited"
        if let e = await model.remove(app: app, g) {
            errorTitle = declined ? String(localized: "Couldn't decline the invite from \(other(g))", comment: "The value is an email address")
                : !g.mine ? String(localized: "Couldn't stop being a contact for \(other(g))", comment: "The value is an email address")
                : who.map { String(localized: "Couldn't remove \($0)", comment: "The value is an email address") } ?? String(localized: "Couldn't remove this contact")
            error = e; working = nil
            return
        }
        let done = declined ? String(localized: "Invite declined.")
            : !g.mine ? String(localized: "You are no longer a trusted contact for \(other(g)).", comment: "The value is an email address")
            : who.map { String(localized: "\($0) is no longer a trusted contact.", comment: "The value is an email address") } ?? String(localized: "This person is no longer a trusted contact.")
        ended = g   // `working` stays: nothing more can be done here
        model.notice = InviteNotice(kind: .ok, title: done, text: "", id: "emergency-notice")
        if onScreen { dismiss() }
        // The row goes when the page is gone: taking it away under the open page would close it a second time.
        let list = model, owner = app
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            await list.forget(app: owner, g)
            UIAccessibility.post(notification: .announcement, argument: done)
        }
    }

    private func run(_ name: String, _ work: () async -> String?) async {
        start(name)
        error = await work()
        working = nil
    }

    private func setCodes(_ g: EmergencyGrant, allow: Bool) async {
        let who = model.who(g)
        await run("codes") { await model.codes(app: app, g, allow: allow) }
        guard error == nil else { return }
        let done = allow ? String(localized: "One-time codes are included for \(who).") : String(localized: "One-time codes are left out for \(who).")
        codesSaid = done
        UIAccessibility.post(notification: .announcement, argument: done)
    }

    private func confirm(_ g: EmergencyGrant) async {
        guard let info, canConfirm else { return }
        start("confirm"); defer { working = nil }
        switch await model.confirm(app: app, g, info: info, compared: phase == .matched) {
        case .done: break
        case .compare(let i):
            // Not compared on this device after all, or their key changed: compare the number first.
            self.info = i; phase = .ask; verified = nil
        case .failed(let m): error = m
        }
    }

    private func decide(_ g: EmergencyGrant, approve: Bool) async {
        wasOpen = g.status == "released"; start(approve ? "allow" : "deny"); defer { working = nil }
        if let e = await model.decide(app: app, g, approve: approve) { error = e; return }
        if approve { allowed = Date() } else { denied = Date() }
    }
}

// MARK: the released vault, read-only

struct EmergencyVaultView: View {
    @Environment(\.theme) private var t
    let owner: String
    let vaults: [EmergencyVault]

    var body: some View {
        List {
            Section {
                InviteBanner(kind: .info, icon: "eye", title: String(localized: "Read-only"),
                             text: String(localized: "This is \(owner)'s vault, opened through emergency access. Nothing here can be changed."),
                             id: "emergency-readonly")
            }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()).listRowSeparator(.hidden)
            ForEach(vaults) { v in
                Section {
                    if v.items.isEmpty { Text("No items").foregroundStyle(t.textSecondary) }
                    ForEach(v.items) { row in
                        NavigationLink {
                            EmergencyItemView(row: row, owner: owner, codeHeld: v.held.contains(row.id), beebeebAccount: v.account.contains(row.id))
                        } label: { ItemRow(row: row) }
                            .accessibilityIdentifier("emergency-item-\(row.item.title)")
                    }
                } header: { Text(v.name) }
            }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Emergency access").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("emergency-vault-screen")
    }
}

/// One item of a released vault. Secrets stay masked until Show; nothing can be edited.
struct EmergencyItemView: View {
    @Environment(\.theme) private var t
    let row: VaultItem
    let owner: String
    /// The item has a one-time code that the owner has not included.
    var codeHeld = false
    /// A login for Beebeeb itself: it comes without its password and codes.
    var beebeebAccount = false
    /// Ids of the fields shown in clear.
    @State private var revealed: Set<String> = []
    @State private var copied = false

    private var item: PassItem { row.item }
    /// The field whose place the account note takes; nil puts the note after the fields.
    private var notePlace: String? { beebeebAccount ? item.passwordField?.id : nil }
    private var shownFields: [ItemField] { item.fields.filter { !$0.value.isEmpty || $0.id == notePlace } }

    var body: some View {
        List {
            Section {
                HStack(spacing: Space.md) {
                    IconTile(text: String(item.title.prefix(1)).uppercased())
                    VStack(alignment: .leading, spacing: 2) {
                        Text(item.title).font(.title3.weight(.semibold))
                        Text(item.typeLabel).font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                }.accessibilityElement(children: .combine).accessibilityIdentifier("emergency-item-title")
            }
            if beebeebAccount || !shownFields.isEmpty {
                Section {
                    ForEach(shownFields) { f in if f.id == notePlace { accountNote } else { fieldRow(f) } }
                    if beebeebAccount, notePlace == nil { accountNote }
                }
            }
            // The core already took out what is held back, in the groups too.
            ForEach(Array(item.sections.enumerated()), id: \.offset) { _, s in
                let filled = s.fields.filter { !$0.value.isEmpty }
                if !filled.isEmpty {
                    Section { ForEach(filled) { f in fieldRow(f) } } header: { if !s.name.isEmpty { Text(verbatim: s.name) } }
                }
            }
            if let secret = item.totp, !secret.isEmpty { Section { codeRow(secret) } }
            else if codeHeld { Section { EmergencyNote(text: EmergencyNote.codeHeld(owner: owner), id: "emergency-code-held") } }
            if !item.urls.isEmpty {
                Section { ForEach(item.urls, id: \.self) { u in Text(u).textSelection(.enabled) } } header: { Text("Websites") }
            }
            if !item.notes.isEmpty {
                Section { Text(item.notes).textSelection(.enabled) } header: { Text("Notes") }
            }
            if let missing = Self.missing(item) {
                Section {} footer: { Text(verbatim: missing).sectionText().accessibilityIdentifier("emergency-missing") }
            }
        }
        .bbList(t).bbColumn(680)
        .navigationTitle("Emergency access").navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("emergency-item-screen")
        .remaskOnBackground { revealed = [] }
    }

    private var accountNote: some View { EmergencyNote(text: EmergencyNote.beebeebAccount, id: "emergency-account-note") }

    /// The one-time code of a stored secret at a moment, from the crate; nil when the secret does not read.
    static func code(_ secret: String, at now: Date) -> TotpState? {
        try? totpState(secretOrUri: secret, unixSecs: UInt64(max(now.timeIntervalSince1970, 0)))
    }

    /// What this item also holds and emergency access cannot give.
    static func missing(_ item: PassItem) -> String? {
        switch (item.passkeys.isEmpty, item.attachments.isEmpty) {
        case (true, true): return nil
        case (false, true): return String(localized: "This item also has a passkey. A passkey can't be used through emergency access.", comment: "Emergency access: an item with a passkey")
        case (true, false): return String(localized: "This item also has files. Files can't be opened through emergency access.", comment: "Emergency access: an item with files")
        case (false, false): return String(localized: "This item also has a passkey and files. They can't be used or opened through emergency access.", comment: "Emergency access: an item with a passkey and files")
        }
    }

    /// The current code with the seconds it has left; the setup key, masked, when no code can be made from it.
    private func codeRow(_ secret: String) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { tick in
            if let st = Self.code(secret, at: tick.date) {
                HStack(spacing: Space.md) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("One-time code").font(.footnote).foregroundStyle(t.textSecondary)
                        Text(verbatim: st.code.count == 6 ? "\(st.code.prefix(3)) \(st.code.suffix(3))" : st.code).font(.bbMono)
                            .accessibilityLabel(Text(verbatim: st.code.map(String.init).joined(separator: " ")))
                            .accessibilityIdentifier("emergency-code")
                    }
                    Spacer(minLength: 4)
                    Text(verbatim: "\(st.remaining)").font(.caption.weight(.semibold).monospacedDigit())
                        .foregroundStyle(st.remaining <= 3 ? t.redText : t.textSecondary)
                        .accessibilityLabel(Text("^[\(st.remaining) second](inflect: true) left", comment: "VoiceOver: time before the one-time code changes"))
                    IconButton(systemName: copied ? "checkmark" : "doc.on.doc", label: copied ? Text("Copied") : Text("Copy one-time code"), id: "emergency-code-copy") { copy(st.code) }
                        .foregroundStyle(t.textSecondary)
                }
            } else {
                fieldRow(ItemField(id: "totp", name: String(localized: "One-time code setup key"), kind: "otp", value: secret))
            }
        }
    }

    private func copy(_ code: String) {
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: code]], options: [.expirationDate: Date().addingTimeInterval(60), .localOnly: true])
        copied = true
        UIAccessibility.post(notification: .announcement, argument: String(localized: "Copied"))
        Task { try? await Task.sleep(for: .seconds(2)); copied = false }
    }

    private func fieldRow(_ f: ItemField) -> some View {
        let secret = f.isSecret, shown = !secret || revealed.contains(f.id)
        return HStack(spacing: Space.md) {
            VStack(alignment: .leading, spacing: 2) {
                Text(f.name.capitalized).font(.footnote).foregroundStyle(t.textSecondary)
                if shown {
                    Text(f.value).font(secret ? .bbMono : .body).textSelection(.enabled)
                } else {
                    Text(verbatim: "••••••••").font(.bbMono).accessibilityLabel("Hidden")
                }
            }
            Spacer(minLength: 4)
            if secret {
                Button {
                    if shown { revealed.remove(f.id) } else { revealed.insert(f.id) }
                } label: { Image(systemName: shown ? "eye.slash" : "eye") }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(shown ? Text("Hide \(f.name)") : Text("Show \(f.name)"))
                    .accessibilityIdentifier("emergency-reveal-\(f.name)")
            }
        }
    }
}
