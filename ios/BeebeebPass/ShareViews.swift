import BeebeebWide
import SwiftUI

/// Share state: vault members (for the avatars on rows) and items shared with this account.
@MainActor
final class ShareModel: ObservableObject {
    @Published var members: [VaultMember] = []
    @Published var shared: [SharedItemRow] = []
    @Published var sharedVaults: [SharedVaultRow] = []
    @Published var vaultCounts: [String: Int] = [:]   // shared vault id -> live items (not deleted, not trashed)
    @Published var titles: [String: String] = [:]   // shareId -> item title (opened, decrypted on device)
    @Published var error: String?
    /// The vault just left while it was the selected one and no other vault took its place (PI-22r on the Vault tab).
    @Published var leftVault: SharedVaultRow?
    /// Item ids shared out from this device's session (the server has no per-item "shared with" list in the exports).
    @Published var sharedOut: [String: [String]] = [:]
    // Whole-vault invites. Recipient side:
    @Published var invites: [InviteRow] = []
    @Published var inviteNotice: InviteNotice?
    @Published var acceptFailed: Set<String> = []
    @Published var inviteNumbers: [String: String] = [:]   // invite id -> the safety number to read out
    var waitingSeen: [String: InviteRow] = [:]
    @Published var finishFailed: [String: String] = [:]   // invite id -> calm message; no automatic retry until pull-to-refresh
    // Owner side:
    @Published var vaultInvites: [InviteRow] = []
    @Published var gone: [InviteRow] = []
    @Published var ownerNotice: InviteNotice?
    @Published var pinList: [PeerPin] = []
    var ownerSeen: [String: InviteRow] = [:]
    /// The vault the owner-side state above belongs to; a different vault clears it (invites of A are not B's).
    private(set) var ownerVault: String?
    /// Invite id -> the address it was typed for (the server keeps none). Written with `keepSent` only.
    private(set) var sentTo: [String: String] = KeyStore().sentTo
    /// The address of an invite just sent to `ownerVault`, until the next read of its invites shows which row is new.
    private var pendingEmail: String?
    /// The invites of `ownerVault` were read, so a row that was not among them is new.
    private var invitesRead = false
    /// The vault `members` belongs to.
    private(set) var membersVault: String?
    @Published private(set) var membersFailed = false
    /// People taken out of the owner's vault who still have items of it that were shared one by one.
    @Published private(set) var leftBehind: [LeftPerson] = []

    init() {
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_DEBUG_INVITE_CHECK"] == "1" {
            let fails = InviteMap.selfCheck()
            let out = fails.isEmpty ? "invite-check: ok" : "invite-check: FAIL " + fails.joined(separator: "; ")
            NSLog("%@", out)
            try? out.write(toFile: NSTemporaryDirectory() + "invite-check.txt", atomically: true, encoding: .utf8)
        }
        #endif
    }

    /// Keeps or drops one key. Every screen has its own `ShareModel`: what another one wrote meanwhile stays.
    private func keepSent(_ key: String, _ email: String?) {
        let kept = KeyStore().sentTo
        sentTo = kept
        sentTo[key] = email
        if sentTo != kept { KeyStore().saveSentTo(sentTo) }
    }

    /// True once the shared-vault list has been read at least once (the header share button waits for it).
    @Published var sharedLoaded = false

    /// `vault`: whose members are read; nil: the selected vault.
    func refresh(app: AppModel, vault: String? = nil) async {
        let s = app.session, vid = vault ?? app.selected?.id
        // Counts the index holds come from there; the rest from the sealed copy on this iPhone: never a whole vault for a number.
        let idx = VaultIndex.shared
        let known = Dictionary(grouping: idx.all, by: \.vaultId).mapValues(\.count)
        let r: (String?, String?, [SharedVaultRow], [String: Int]?) = await Task.detached {
            var rows: [SharedVaultRow] = [], counts: [String: Int] = [:]
            var sv: [SharedVaultRow]?
            if let j = try? s.sharedVaults(), let list = try? Decode.sharedVaults(j) {
                sv = list; rows = list
                for v in list {
                    if let n = known[v.vaultId] { counts[v.vaultId] = n }
                    else if let p = try? ItemCache.pull(session: s, vaultId: v.vaultId, shown: nil) { counts[v.vaultId] = p.items.count }
                }
            }
            return (vid.flatMap { try? s.members(vaultId: $0) }, try? s.sharedItems(), rows, sv == nil ? nil : counts)
        }.value
        guard app.session === s else { return }   // an answer for the account that was here before
        if let j = r.0, let m = try? Decode.members(j) { members = m; membersVault = vid }
        if let j = r.1, let list = try? Decode.shared(j) {
            shared = list
            // One that was taken back, or that travel mode hides, goes from Search too, and its open page closes.
            if app.stage == .unlocked { SharedItems.shared.keepOnly(Set(list.map(\.shareId))) }
        }
        if let c = r.3 { sharedVaults = r.2; vaultCounts = c; sharedLoaded = true; app.sharedVaultIds = Set(r.2.map(\.vaultId)) }
        await refreshInvites(app: app)
    }

    enum LeaveOutcome { case done, failed(String) }

    /// Leaves one shared item (PI-22l). Nothing changes locally unless the server call worked.
    func leaveItem(_ row: SharedItemRow, app: AppModel) async -> LeaveOutcome {
        let s = app.session, id = row.shareId
        let err: String? = await Task.detached { do { try s.leaveItemShare(shareId: id); return nil } catch { return AppModel.message(error) } }.value
        if let err { return .failed(err) }
        shared.removeAll { $0.shareId == id }
        titles[id] = nil
        SharedItems.shared.clear()   // Search must not find it any more; the next search reads the others again
        SharedItems.shared.keepOnly(Set(shared.map(\.shareId)))   // its page, open on another tab, closes
        return .done
    }

    /// Leaves a shared vault (PI-22n): core drops the vault's key and cached items. Then the app's vault list is reloaded.
    func leaveVault(_ v: SharedVaultRow, app: AppModel) async -> LeaveOutcome {
        let s = app.session, id = v.vaultId
        let err: String? = await Task.detached { do { try s.leaveSharedVault(vaultId: id); return nil } catch { return AppModel.message(error) } }.value
        if let err { return .failed(err) }
        sharedVaults.removeAll { $0.vaultId == id }
        vaultCounts[id] = nil
        shared.removeAll { $0.vaultId == id }
        let wasSelected = app.selected?.id == id
        if wasSelected { app.leftMarker = nil; let gone = app.selected; app.selected = nil; app.items = []; app.leftMarker = gone }
        await app.loadVaults()
        leftVault = (wasSelected && app.selected == nil) ? v : nil
        await refresh(app: app)
        return .done
    }

    func openTitle(_ row: SharedItemRow, app: AppModel) async -> PassItem? {
        let s = app.session, id = row.shareId
        let json: String? = await Task.detached { try? s.openSharedItem(shareId: id) }.value
        guard let json, let o = try? Decode.sharedOpened(json) else { return nil }
        titles[id] = o.item.title
        return o.item
    }

    /// The pins this device holds (core's peers store), to tell a person compared before.
    func pins(app: AppModel) async -> [PeerPin] {
        let s = app.session
        let j: String? = await Task.detached { try? s.peersList() }.value
        return CompareCodec.pins(j)
    }

    /// `repinKey`: after a changed key was compared, pin the new key first (core refuses to seal otherwise).
    /// Whole-vault share: core's `invite` (the invitee accepts, then the owner approves and compares).
    func inviteToVault(app: AppModel, vault: String, email: String, role: String) async -> ShareOutcome {
        let s = app.session
        if ownerVault != vault || !invitesRead { await refreshOwner(app: app, vault: vault) }
        let known = ownerVault == vault && invitesRead
        let out: ShareOutcome = await Task.detached {
            do { try s.invite(vaultId: vault, email: email, roleName: role); return .done }
            catch {
                if rawShareError(error).contains("key_entry_protected") {
                    return .failed(String(localized: "This vault holds your Beebeeb Pass entry with your 12 words, so it can't be shared."))
                }
                return CompareCodec.outcome(for: rawShareError(error), pin: nil) ?? .failed(AppModel.message(error))
            }
        }.value
        await app.savePeersIfDirty()
        if case .done = out, known, ownerVault == vault { pendingEmail = email.trimmingCharacters(in: .whitespaces).lowercased() }
        return out
    }

    func share(app: AppModel, vault: String, item: String, email: String, role: String,
               compared: Bool = false, keyFp: String = "", repinUser: String? = nil) async -> ShareOutcome {
        let s = app.session
        let pins = await pins(app: app)
        let pin = pins.first { $0.email.caseInsensitiveCompare(email) == .orderedSame }
        let out: ShareOutcome = await Task.detached {
            do {
                if let u = repinUser { try s.peerRepin(email: email, userId: u, compared: true, keyFp: keyFp) }
                try s.shareItem(vaultId: vault, itemId: item, email: email, roleName: role, compared: compared, keyFp: keyFp)
                return .done
            } catch {
                return CompareCodec.outcome(for: rawShareError(error), pin: pin) ?? .failed(AppModel.message(error))
            }
        }.value
        await app.savePeersIfDirty()
        if case .done = out, !(sharedOut[item] ?? []).contains(where: { $0.caseInsensitiveCompare(email) == .orderedSame }) { sharedOut[item, default: []].append(email) }
        return out
    }
}

/// Core's own error text. `AppModel.message` hides anything with braces, so the compare and unknown-recipient codes
/// (`compare_required:{...}`, `unknown_recipient`) must be read from the raw text before it is softened.
private func rawShareError(_ e: Error) -> String {
    switch e {
    case PassFfiError.Failed(let m): return m
    case FetchError.Network(let m): return m
    default: return "\(e)"
    }
}

private func initials(_ email: String) -> String { String(email.prefix(1)).uppercased() }

/// Small overlapping avatars for a row: the other members of the vault plus anyone this item was shared to.
struct SharedAvatars: View {
    @Environment(\.theme) private var t
    @ScaledMetric private var dot: CGFloat = 20
    let emails: [String]
    var body: some View {
        if !emails.isEmpty {
            HStack(spacing: -6) {
                ForEach(Array(emails.prefix(3).enumerated()), id: \.offset) { _, e in
                    Text(initials(e)).font(.caption2.weight(.bold)).frame(width: dot, height: dot)
                        .background(t.accent, in: Circle()).foregroundStyle(t.accentTextOn)
                        .overlay(Circle().stroke(t.card, lineWidth: 1.5))
                }
            }.accessibilityElement(children: .ignore)
                .accessibilityLabel(Text("Shared with ^[\(emails.count) person](inflect: true)", comment: "VoiceOver: the avatars on a vault row"))
                .accessibilityIdentifier("shared-avatars")
        }
    }
}

/// PI-21..21d: share one item with a Beebeeb address.
struct ShareSheet: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let row: VaultItem
    /// PI-21m: the vault header opens the sheet on "Whole vault"; an item's Share opens on "This item".
    let startWhole: Bool
    init(row: VaultItem, startWhole: Bool = false) { self.row = row; self.startWhole = startWhole; _wholeVault = State(initialValue: startWhole) }
    @State private var email = ""
    @State private var canEdit = false
    @State private var wholeVault: Bool
    @State private var working = false
    @State private var error: String?
    @State private var compare: CompareInfo?
    @State private var phase: ComparePhase = .ask
    @State private var unknown = false
    @State private var pins: [PeerPin] = []
    @State private var sharing = false   // whole vault: the Sharing view (people, invites) instead of the form
    @State private var itemShares: [SentShare]?   // who has this item; nil: not read (yet)
    @State private var itemSharesError: String?
    @State private var itemRead = 0   // the newest read of `itemShares`; the answer of an earlier one is dropped
    /// What the last share or "Stop sharing" of this item did.
    @State private var itemLine: InviteNotice?
    @State private var itemChanged = false
    @State private var stopping: SentShare?

    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.bbWidth) private var width
    /// Without a plan nothing can be shared, so the vault's page is only its people.
    private var showsSharing: Bool { wholeVault && (sharing || !app.mayWrite) }
    private var valid: Bool { email.contains("@") && email.contains(".") }
    private var typed: String { email.trimmingCharacters(in: .whitespaces).lowercased() }
    private var verifiedPin: PeerPin? { pins.first { $0.compared && $0.email == typed } }
    /// Share stays off while a compare is open and not confirmed.
    private var canShare: Bool { valid && !working && (wholeVault || compare == nil || phase == .matched) }
    private var vaultName: String { (app.vaults + [app.selected].compactMap { $0 }).first { $0.id == row.vaultId }?.name ?? String(localized: "the vault", comment: "Stands in for a vault's name inside a sentence") }
    private var submitButton: some View {
        PrimaryButton(title: working ? String(localized: "Sharing.", comment: "Share sheet: the button while the share is being sent") : (wholeVault ? String(localized: "Send invite") : String(localized: "Share", comment: "Share sheet: the button that shares the item")), busy: working, id: "share-submit") { Task { await send() } }
            .disabled(!canShare).keyboardShortcut(stopping == nil ? KeyboardShortcut("s") : nil)
    }

    var body: some View {
        ZStack {
            if app.localUnlocked { NavigationStack { NeedsSyncCard(area: LocalizedStringResource("Share", comment: "The area that needs sync: sharing an item")) } } else { accountBody }
        }
        .modifier(SyncSheetHost(onDismiss: { if !app.localUnlocked { dismiss() } }))   // sync is on: `row` is of the offline vault that is gone
        // Its vault went away (travel mode, left, taken back): the page closes and never shows another vault.
        .onChange(of: app.vaults.contains { $0.id == row.vaultId }) { was, here in
            if was, !here, app.stage == .unlocked { dismiss() }
        }
    }

    private var accountBody: some View {
        NavigationStack {
            ScrollViewReader { proxy in
            Form {
                if showsSharing {
                    Section {
                        VaultSharingBody(vaultId: row.vaultId, vaultName: vaultName, itemCount: app.items.count,
                                         onInviteAgain: { sharing = false; email = "" })
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                } else {
                    if app.mayWrite {
                    Section {
                        Picker("Scope", selection: $wholeVault) {
                            Text("This item").tag(false); Text("Whole vault").tag(true)
                        }.pickerStyle(.segmented).labelsHidden().accessibilityIdentifier("share-scope")
                        .onChange(of: wholeVault) { _, v in
                            compare = nil; phase = .ask; unknown = false; error = nil
                            if v { Task { await openSharing() } } else if itemShares == nil { Task { await loadItemShares() } }
                        }
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
                    if wholeVault { Section { VaultCard(name: vaultName, items: app.items.count) }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()) }
                    Section {
                        BBField(label: String(localized: "Beebeeb address", comment: "Share sheet: the recipient's email address"), icon: "envelope", text: $email, id: "share-email") {
                            if compare?.changed == true { StatusPill(text: String(localized: "Key changed"), icon: "shield", kind: .red, id: "share-pill-changed") }
                            else if compare != nil { StatusPill(text: String(localized: "Found", comment: "Share sheet: the address has a Beebeeb account"), icon: "checkmark", id: "share-pill-found") }
                            else if verifiedPin != nil { StatusPill(text: String(localized: "Verified", comment: "Share sheet: this person's key was compared before"), icon: "shield", id: "share-pill-verified") }
                        }
                        .overlay(alignment: .bottom) {
                            if unknown, !typeSize.isAccessibilitySize { RoundedRectangle(cornerRadius: Radius.xl).stroke(t.redText, lineWidth: 1.5).frame(height: 46).allowsHitTesting(false) }
                        }
                        .onChange(of: email) { _, _ in
                            if compare != nil || unknown || error != nil { compare = nil; phase = .ask; unknown = false; error = nil }
                        }
                        if unknown { UnknownRecipientNote() }
                        if let compare, !wholeVault {
                            CompareCard(info: compare, email: typed, phase: phase,
                                        onMatch: { phase = .matched }, onMismatch: { phase = .mismatch },
                                        onUndo: { phase = .ask }, onAgain: { phase = .ask })
                        } else if let p = verifiedPin, !wholeVault {
                            VerifiedCard(email: typed, date: p.date)
                        }
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)).listRowSeparator(.hidden)
                    // PI-21f/i/m: Permission is one bare row (label left, the two choices right), then the grey note box.
                    // PI-21b (no account): no Permission row, the note stays.
                    Section {
                        if !unknown {
                            // At the accessibility sizes the label goes above the two choices, which then get the full width.
                            let row = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.sm)) : AnyLayout(HStackLayout(spacing: Space.md))
                            row {
                                Text("Permission").font(.body).foregroundStyle(t.text).accessibilityHidden(true)
                                if !typeSize.isAccessibilitySize { Spacer(minLength: Space.sm) }
                                Picker("Permission", selection: $canEdit) {
                                    Text("Can view").tag(false); Text("Can edit").tag(true)
                                }.pickerStyle(.segmented).labelsHidden().fixedSize(horizontal: !typeSize.isAccessibilitySize, vertical: true)
                                    .accessibilityLabel(Text("Permission")).accessibilityIdentifier("share-permission")
                            }.padding(.horizontal, 4)
                        }
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Image(systemName: "info.circle").accessibilityHidden(true)
                            Text(wholeVault ? "They accept in Shared with me. Then you compare a safety number with them and approve. Nothing in \(vaultName) is shared until you do."
                                 : "The recipient needs a Beebeeb account. They get \(row.item.title) re-encrypted for them; Beebeeb can't read it.")
                        }
                            .font(.footnote).foregroundStyle(t.textSecondary)
                            .padding(14).frame(maxWidth: .infinity, alignment: .leading)
                            .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                            .accessibilityElement(children: .combine).accessibilityIdentifier("share-note")
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)).listRowSeparator(.hidden)
                    if let error {
                        Section { Text(error).font(.footnote).foregroundStyle(t.redText).accessibilityIdentifier("share-error") }
                    }
                    if width == .narrow, !unknown {
                        Section { submitButton }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                    }
                    }
                    if !wholeVault { sharedWith }
                }
            }
            .listSectionSpacing(12).contentMargins(.top, 8, for: .scrollContent)
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .bottom) {
                if width != .narrow, !showsSharing, app.mayWrite, !unknown {
                    submitButton.padding(.horizontal, 16).padding(.vertical, 8).background(t.bg)
                }
            }
            .task {
                pins = await shares.pins(app: app)
                if startWhole { await openSharing() } else { await loadItemShares() }
                #if DEBUG
                if InviteDebug.ownerStage != nil { wholeVault = true; await openSharing(); sharing = InviteDebug.ownerStage != "send" }
                #endif
            }
            .navigationTitle(wholeVault ? (showsSharing ? "Sharing" : "Share \(vaultName)") : "Share \(row.item.title)").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(showsSharing || itemChanged ? "Done" : "Cancel") { dismiss() }.keyboardShortcut(.cancelAction).disabled(working).accessibilityIdentifier("share-cancel") }
            }
            .interactiveDismissDisabled(working)
            .onChange(of: itemLine) { _, line in
                guard let line else { return }
                withAnimation { proxy.scrollTo("share-line", anchor: .center) }
                announce(line)
            }
            .sheet(item: $stopping) { x in
                TakeBackSheet(target: TakeBackTarget(email: address(of: x), role: x.role, item: true)) { await stop(x) }
                    .environmentObject(app).environment(\.theme, t)
                .bbSheetSize()
            }
            }
        }
        .presentationDetents([.large])
    }

    // MARK: who has this item (PI-28..29c)

    /// What the last action did, and under it the people this item was shared with one by one.
    @ViewBuilder private var sharedWith: some View {
        if let n = itemLine {
            Section { InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id).id("share-line") }
                .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
        }
        Section {
            VStack(alignment: .leading, spacing: Space.md) {
                peopleHeader(t, Text("Shared with", comment: "Share sheet: header over the people who have this item")).padding(.leading, 16)
                if let itemSharesError {
                    InviteBanner(kind: .err, title: String(localized: "Couldn't load who has this item"), text: itemSharesError, id: "share-people-error")
                    QuietButton(title: String(localized: "Try again"), id: "share-people-retry") { Task { await loadItemShares() } }
                } else {
                    inviteCard(t) {
                        if let list = itemShares {
                            if list.isEmpty {
                                Text("You haven't shared this item with anyone.").font(.body).foregroundStyle(t.textSecondary)
                                    .padding(.horizontal, 14).padding(.vertical, 10).frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                                    .accessibilityIdentifier("share-people-none")
                            }
                            ForEach(Array(list.enumerated()), id: \.element.id) { i, x in
                                let who = address(of: x)
                                let title = who ?? unknownSharePerson(x, vault: row.vaultId)
                                PersonLine(initial: String(title.prefix(1)), title: title, sub: sharedByLine(x, vault: row.vaultId), role: roleWord(x.role),
                                           action: PersonAction(title: String(localized: "Stop sharing"),
                                                                label: String(localized: "Stop sharing with \(who ?? thisPerson)", comment: "VoiceOver: take a shared item back; the value is an email address"),
                                                                id: "share-stop-\(who ?? x.recipientId)") { itemLine = nil; stopping = x })
                                    .disabled(working)
                                if i < list.count - 1 { Divider().overlay(t.separator).padding(.leading, 58) }
                            }
                        } else {
                            LoadingLine(id: "share-people-loading")
                        }
                    }.accessibilityIdentifier("share-people")
                }
            }
        }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
    }

    /// The address from this iPhone's pins, else from the members of the vault.
    private func address(of x: SentShare) -> String? {
        if !x.recipientEmail.isEmpty { return x.recipientEmail }
        guard shares.membersVault == row.vaultId, let m = shares.members.first(where: { $0.userId == x.recipientId }), !m.email.isEmpty else { return nil }
        return m.email
    }

    /// "Shared by <address>", or nil when the owner shared it (or it is not known who did).
    private func sharedByLine(_ x: SentShare, vault: String) -> String? {
        guard let by = x.sharedBy, !by.isEmpty else { return nil }
        let email = shares.knownEmail(by, vault: vault)
        return email.map { String(localized: "Shared by \($0)", comment: "Share sheet: who shared this item with someone; the value is an email address") }
            ?? String(localized: "Shared by somebody else in this vault", comment: "Share sheet: who shared this item with someone, their address is not known")
    }

    /// A person whose address is not known is named by the manager who shared the item when that manager is known.
    private func unknownSharePerson(_ x: SentShare, vault: String) -> String {
        if let manager = shares.knownEmail(x.sharedBy ?? "", vault: vault) {
            return String(localized: "Somebody \(manager) shared this with", comment: "Share sheet: a person whose address is not known; the value is the email address of the manager who shared the item")
        }
        return unknownPerson
    }

    private func loadItemShares() async {
        itemRead += 1
        let mine = itemRead
        if itemSharesError != nil { itemShares = nil; itemSharesError = nil }
        let read = await shares.itemShares(app: app, vault: row.vaultId, item: row.id)
        guard mine == itemRead else { return }
        switch read {
        case .success(let list): itemShares = list; itemSharesError = nil
        case .failure(let f): itemShares = nil; itemSharesError = f.offline ? String(localized: "Pass couldn't reach Beebeeb.") : f.text
        }
    }

    private func stop(_ x: SentShare) async {
        let who = address(of: x)
        var failed = await shares.stopSharing(x, app: app)
        if failed == nil { itemShares?.removeAll { $0.id == x.id } }
        await loadItemShares()
        // Only the answer was lost: the fresh list says that it is gone. Travel mode leaves the shares of a hidden vault out of
        // that list without an error, so it counts only when the vault itself could be read.
        if failed != nil, let now = itemShares, !now.contains(where: { $0.id == x.id }),
           await shares.refreshOwner(app: app, vault: row.vaultId) { failed = nil }
        if failed == nil, itemShares?.contains(where: { $0.id == x.id }) == true { failed = AppModel.tryAgainCopy }
        if let failed {
            itemLine = InviteNotice(kind: .err, title: String(localized: "Couldn't stop sharing with \(who ?? thisPerson)", comment: "The value is an email address"), text: failed, id: "share-line")
        } else {
            itemChanged = true
            itemLine = InviteNotice(kind: .ok, title: who.map { String(localized: "\($0) no longer has it", comment: "The value is an email address; an item is not shared any more") } ?? String(localized: "This person no longer has it"), text: "", id: "share-line")
        }
    }

    /// Whole vault: people, open invites (or news about one) show the Sharing view, and so does a list of people that could not
    /// be read; a vault of only you shows the form.
    private func openSharing() async {
        await shares.refreshOwner(app: app, vault: row.vaultId)
        sharing = shares.members.count > 1 || !shares.leftBehind.isEmpty || !shares.vaultInvites.isEmpty || !shares.gone.isEmpty || shares.ownerNotice != nil || shares.membersFailed
    }

    private func send() async {
        working = true; error = nil; itemLine = nil; defer { working = false }
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        let e = typed
        let matched = phase == .matched ? compare : nil
        let r = wholeVault
            ? await shares.inviteToVault(app: app, vault: row.vaultId, email: e, role: canEdit ? "editor" : "viewer")
            : await shares.share(app: app, vault: row.vaultId, item: row.id, email: e, role: canEdit ? "editor" : "viewer",
                                   compared: matched != nil, keyFp: matched?.keyFp ?? "",
                                   repinUser: matched?.changed == true ? matched?.userId : nil)
        switch r {
        case .done:
            if wholeVault { shares.ownerNotice = nil; shares.gone = []; await shares.refreshOwner(app: app, vault: row.vaultId); sharing = true }
            else {
                itemChanged = true
                compare = nil; phase = .ask; canEdit = false; email = ""
                pins = await shares.pins(app: app)
                await loadItemShares()
                itemLine = InviteNotice(kind: .ok, title: String(localized: "\(e) can now open \(row.item.title).", comment: "The first value is an email address, the second an item's title"), text: "", id: "share-done")
            }
        case .compare(let info): compare = info; phase = .ask; pins = await shares.pins(app: app)
        case .unknownRecipient: unknown = true
        case .failed(let m): error = m
        }
    }
}

/// "3 Mar 2026"; nil for no date (0).
private func sinceDate(_ unix: Int64) -> String? {
    guard unix > 0 else { return nil }
    return String(localized: "since \(CompareCodec.day(Date(timeIntervalSince1970: TimeInterval(unix))))", comment: "Shared with me: shared since this date, such as 3 Mar 2026")
}

private func roleWord(_ role: String) -> String { InviteMap.roleWord(role) }

/// The sender is always an address, never a name.
func senderLabel(_ email: String) -> String { email.contains("@") ? email : String(localized: "Another Beebeeb account", comment: "Stands in for a sender whose address is not known") }

/// "1 item", "3 items": the plural comes from the string catalog (automatic grammar agreement).
private func itemsWord(_ n: Int) -> String { bbPlural("^[\(n) item](inflect: true)") }

/// Stand in for a person whose address is not known: in a row, and inside a sentence.
private var unknownPerson: String { String(localized: "Somebody you have not shared with before", comment: "Stands in for a person whose address is not known") }
private var thisPerson: String { String(localized: "this person", comment: "Stands in for an email address that is not known, inside a sentence") }

/// VoiceOver reads the line about what was done, after the sheet that did it has gone.
@MainActor private func announce(_ n: InviteNotice) {
    let words = [n.title, n.text].filter { !$0.isEmpty }.joined(separator: ". ")
    Task { try? await Task.sleep(for: .milliseconds(700)); UIAccessibility.post(notification: .announcement, argument: words) }
}

/// The small caps header over a card of people (PI-21n, PI-21o, PI-28).
private func peopleHeader(_ t: Theme, _ words: Text = Text("People with access")) -> some View {
    words.textCase(.uppercase).font(.footnote).tracking(0.4).foregroundStyle(t.textSecondary)
        .accessibilityAddTraits(.isHeader)
}

/// Destructive full-width action: the red main button.
private struct DestructiveButton: View {
    let title: String
    var busy = false
    let id: String
    let action: () -> Void
    var body: some View {
        Button(role: .destructive, action: action) {
            HStack(spacing: 8) {
                if busy { ProgressView().tint(.white) }
                Text(title)
            }
        }
        .buttonStyle(MainButtonStyle(danger: true, busy: busy))
        .disabled(busy).accessibilityLabel(title).accessibilityIdentifier(id)
    }
}

/// Icon + two-line row of the leave / decline sheets.
private struct InfoLine: View {
    @Environment(\.theme) private var t
    @ScaledMetric private var iconW: CGFloat = 28
    let icon: String, title: String, sub: String
    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.body).foregroundStyle(t.textSecondary).frame(width: iconW).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body).fixedSize(horizontal: false, vertical: true)
                Text(sub).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 16).padding(.vertical, 8)
    }
}

/// The body of a confirm sheet (PI-21o, PI-22l, PI-22x): heading, card and red button in one column at the list
/// margin, in a sheet exactly as tall as that column, so nothing is left under the button.
private struct ConfirmSheet<C: View, B: View>: View {
    @Environment(\.theme) private var t
    @Environment(\.bbWidth) private var width
    let title: String, cancel: String, cancelId: String
    var busy = false   // at work: it can't be cancelled
    let dismiss: () -> Void
    @ViewBuilder let content: () -> C
    @ViewBuilder let bottom: () -> B
    @State private var column: CGFloat = 0
    @State private var bars: CGFloat = 0
    @State private var bottomBar: CGFloat = 0
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    content()
                    if width == .narrow { bottom() }
                }
                    .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 5)   // the sheet adds about 29 pt under its detent
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { column = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            // Only the bar counts: the bottom inset of a floating sheet changes with its height (22x got 31 pt more than 22l).
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { bars = $0 }
            .ignoresSafeArea(.container, edges: width == .narrow ? .bottom : [])
            .safeAreaInset(edge: .bottom) {
                if width != .narrow {
                    bottom().padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 5).background(t.bg)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { bottomBar = $0 }
                }
            }
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(cancel, action: dismiss).keyboardShortcut(.cancelAction).disabled(busy).accessibilityIdentifier(cancelId) } }
        }
        .presentationDetents([column > 0 ? .height(column + bars + (width == .narrow ? 0 : bottomBar)) : .medium])
    }
}

/// The rows of a confirm sheet's card, with a hairline between them that starts after the icon.
private func infoCard(_ t: Theme, _ rows: [(String, String, String)], id: String? = nil) -> some View {
    inviteCard(t) {
        ForEach(Array(rows.enumerated()), id: \.offset) { i, r in
            InfoLine(icon: r.0, title: r.1, sub: r.2)
                .accessibilityElement(children: .combine).accessibilityIdentifier(id.map { "\($0)-\(i)" } ?? "")
            if i < rows.count - 1 { Divider().overlay(t.separator).padding(.leading, 58) }
        }
    }
}

/// Heading block at the top of a confirm sheet.
private struct SheetHeading: View {
    @Environment(\.theme) private var t
    let title: String, sub: String, id: String
    /// An address in the title breaks after its @ or a dot, without a hyphen that is not in it. Only for the eye.
    private var shown: String { title.replacingOccurrences(of: "@", with: "@\u{200B}").replacingOccurrences(of: ".", with: ".\u{200B}") }
    private var longAddress: Bool { title.contains("@") && title.count > 34 }
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: shown).font(longAddress ? .title2.bold() : .title.bold()).fixedSize(horizontal: false, vertical: true)
                .accessibilityLabel(Text(verbatim: title)).accessibilityAddTraits(.isHeader).accessibilityIdentifier(id)
            Text(sub).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

private enum LeaveTarget: Identifiable {
    case item(SharedItemRow, title: String)
    case vault(SharedVaultRow, count: Int?)
    var id: String {
        switch self { case .item(let r, _): return "i-" + r.shareId; case .vault(let v, _): return "v-" + v.vaultId }
    }
}

/// Green (done) or red (error) notice, PI-22m / PI-22o / PI-22p.
private struct NoticeBanner: View {
    @Environment(\.theme) private var t
    let ok: Bool
    let title: String
    let text: String
    let id: String
    var body: some View {
        let c = ok ? t.green : t.redText
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: ok ? "checkmark" : "exclamationmark.circle").font(.subheadline.weight(.semibold)).foregroundStyle(c).padding(.top, 2).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true)
                Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .background((ok ? t.green : t.red).opacity(0.16), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// PI-22l / PI-22n / PI-22p / PI-22q: the leave sheet for one shared item or vault.
private struct LeaveSheet: View {
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let target: LeaveTarget
    let run: () async -> ShareModel.LeaveOutcome
    let onDone: (_ title: String, _ text: String) -> Void
    @State private var working = false
    @State private var error: String?

    private var isVault: Bool { if case .vault = target { return true }; return false }
    private var name: String {
        switch target { case .item(_, let t): return t; case .vault(let v, _): return v.name }
    }
    private var from: String {
        switch target { case .item(let r, _): return senderLabel(r.fromEmail); case .vault(let v, _): return senderLabel(v.fromEmail) }
    }
    private var count: Int? { if case .vault(_, let n) = target { return n }; return nil }
    private var rows: [(String, String, String)] {
        let keeps = String(localized: "\(from) keeps it", comment: "The value is the sender's email address")
        if isVault {
            let n = count
            return [("lock", String(localized: "You lose access"), n.map { bbPlural("You can't open its ^[\($0) item](inflect: true) anywhere.") } ?? String(localized: "You can't open its items anywhere.")),
                    ("person.2", keeps, String(localized: "Items you added stay with them.")),
                    ("trash", String(localized: "Removed from this \(BBDevice.word)"), n.map { bbPlural(LocalizedStringResource("^[\($0) item](inflect: true) cached here: deleted.", comment: "Leave vault: what happens to the items kept on this iPhone")) } ?? String(localized: "The items cached here are deleted."))]
        }
        return [("lock", String(localized: "You lose access"), String(localized: "You can't open it on any device.")),
                ("person.2", keeps, String(localized: "Only they can share it with you again.")),
                ("trash", String(localized: "Removed from this \(BBDevice.word)"), String(localized: "The copy cached here is deleted now."))]
    }

    var body: some View {
        ConfirmSheet(title: isVault ? String(localized: "Leave vault") : String(localized: "Leave item"), cancel: String(localized: "Cancel"), cancelId: "leave-sheet-cancel", busy: working, dismiss: { dismiss() }) {
            SheetHeading(title: String(localized: "Leave \(name)?", comment: "The value is a vault's or an item's name"),
                         sub: isVault ? String(localized: "\(from) shared this vault with you.") : String(localized: "\(from) shared this item with you."), id: "leave-sheet-heading")
            if let error {
                NoticeBanner(ok: false, title: String(localized: "Couldn't leave \(name)"),
                             text: ShareModel.isOffline(error)
                                ? String(localized: "Pass couldn't reach Beebeeb. Nothing changed: you still have access and nothing was removed. Try again when you're online.")
                                : error,
                             id: "leave-sheet-error")
            }
            infoCard(t, rows, id: "leave-sheet-row")
        } bottom: {
            DestructiveButton(title: error == nil ? String(localized: "Leave \(name)") : String(localized: "Try again"), busy: working, id: "leave-sheet-confirm") { Task { await leave() } }
        }
        .interactiveDismissDisabled(working)
    }

    private func leave() async {
        working = true; defer { working = false }
        switch await run() {
        case .done:
            if isVault {
                onDone(String(localized: "You left \(name)"),
                       count.map { bbPlural("^[\($0) item](inflect: true) removed from this \(BBDevice.word). \(from) still has the vault and can share it with you again.") }
                        ?? String(localized: "Its items were removed from this \(BBDevice.word). \(from) still has it and can share it with you again."))
            } else {
                onDone(String(localized: "You left \(name)"), String(localized: "It was removed from this \(BBDevice.word). \(from) still has it and can share it with you again."))
            }
            dismiss()
        case .failed(let m): error = m
        }
    }
}

/// The recipient Decline and owner Cancel-the-invite buttons (core decline_invite / cancel_invite, po-73).
enum InviteWired {
    static let decline = true
    static let cancel = true
}

/// The two rules of PI-22 on the Vault tab, kept pure so a DEBUG check can run them.
enum SharedGate {
    /// "Shared with me" is reachable with shared items or shared vaults (an account with only a shared vault has no items).
    /// Open invitations of this account (set by ShareModel.refreshInvites): an invite alone makes the row reachable (PI-22t).
    nonisolated(unsafe) static var invites = 0
    static func showRow(items: Int, vaults: Int) -> Bool { items > 0 || vaults > 0 || invites > 0 }
    static func rowSubtitle(items: Int, vaults: Int) -> String {
        var parts: [String] = []
        if invites > 0 { parts.append(bbPlural("^[\(invites) invitation](inflect: true)")) }
        if vaults > 0 { parts.append(bbPlural("^[\(vaults) vault](inflect: true)")) }
        if items > 0 || (vaults == 0 && invites == 0) { parts.append(itemsWord(items)) }
        return parts.joined(separator: " · ")
    }
    /// AppModel.message's text for core's "unknown vault": left, taken back, or hidden by travel mode.
    static let vaultGone = "That vault isn't available on this \(BBDevice.word)."
}

/// PI-22r: what a vault shows after you left it and open it again.
struct LeftVaultView: View {
    @Environment(\.theme) private var t
    @ScaledMetric private var tile: CGFloat = 52
    var from: String = ""
    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: "person.2").font(.title).foregroundStyle(t.textSecondary).frame(width: tile, height: tile)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityHidden(true)
            Text("You left this vault.").font(.title2.bold()).multilineTextAlignment(.center).accessibilityAddTraits(.isHeader).accessibilityIdentifier("left-vault-title")
            Text("Its items were removed from this \(BBDevice.word). \(senderLabel(from)) still has it and can share it with you again.")
                .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
        }
        .padding(.horizontal, 28).frame(maxWidth: .infinity, maxHeight: .infinity).bbColumn(680)
    }
}

/// PI-22: vaults and items other people shared with this account, with Leave.
struct SharedWithMeView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @ScaledMetric private var tileSize: CGFloat = 32
    @State private var opened: [String: PassItem] = [:]
    /// The shares that were asked for their item, opened or not.
    @State private var tried: Set<String> = []
    @State private var leaving: LeaveTarget?
    @State private var done: (title: String, text: String)?
    @State private var declining: InviteRow?
    @State private var busyInvite: String?
    @Environment(\.dynamicTypeSize) private var typeSize

    private let footnote: LocalizedStringKey = "Leaving a shared vault removes it from your devices. It stays with the people who still share it."

    private func header(_ s: LocalizedStringKey, _ id: String) -> some View {
        Text(s).accessibilityIdentifier(id)
    }

    private func pill(_ role: String) -> some View {
        Text(roleWord(role)).font(.caption.weight(.medium))
            .foregroundStyle(t.textSecondary).padding(.horizontal, 8).padding(.vertical, 3)
            .background(t.badge, in: Capsule()).accessibilityIdentifier("shared-role")
    }

    private func vaultRow(_ v: SharedVaultRow) -> some View {
        let sub = ([senderLabel(v.fromEmail), sinceDate(v.joinedAt)] + [shares.vaultCounts[v.vaultId].map(itemsWord)]).compactMap { $0 }.joined(separator: " · ")
        return HStack(spacing: 12) {
            Image(systemName: "person.2").font(.subheadline).foregroundStyle(t.textSecondary)
                .frame(width: tileSize, height: tileSize).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(v.name).font(.body).accessibilityIdentifier("shared-vault-name")
                if typeSize.isAccessibilitySize { pill(v.role) }
                Text(sub).font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(subLines).truncationMode(.tail)
                    .accessibilityIdentifier("shared-vault-sub")
            }
            Spacer(minLength: 8)
            if !typeSize.isAccessibilitySize { pill(v.role) }
        }
        .accessibilityElement(children: .combine).accessibilityIdentifier("shared-vault-row-\(v.name)")
    }

    private func leaveVaultButton(_ v: SharedVaultRow) -> some View {
        Button(role: .destructive) { leaving = .vault(v, count: shares.vaultCounts[v.vaultId]) } label: {
            Label("Leave \(v.name)", systemImage: "minus.circle").redWords()
        }.hoverEffect(.highlight).accessibilityIdentifier("shared-leave-vault-\(v.name)")
    }

    /// An opened item leads to its page; one that can't be opened (yet) is a plain row without an arrow.
    private func itemRow(_ s: SharedItemRow) -> some View {
        Group {
            if let item = opened[s.id] {
                PassLink(OpenPage.shared(s, VaultItem(id: s.itemId, vaultId: s.vaultId, item: item), shares)) { itemRowContent(s) }
            } else { itemRowContent(s) }
        }
        .accessibilityIdentifier("shared-row-\(s.fromEmail)")
        .accessibilityAction(named: Text("Leave", comment: "VoiceOver action on a shared item: stop having access")) { leaving = itemTarget(s) }
    }

    private func itemRowContent(_ s: SharedItemRow) -> some View {
        let item = opened[s.id]
        let title = item?.title ?? (tried.contains(s.id) ? String(localized: "An item you can't open yet", comment: "Stands in for the title of a shared item that could not be opened") : sharedItem)
        let sub = [senderLabel(s.fromEmail), sinceDate(s.createdAt)].compactMap { $0 }.joined(separator: " · ")
        // PI-22: two lines per row, the name and one shortened line (sender and date); no field lines.
        return HStack(spacing: 12) {
            Text(String((item?.title ?? s.fromEmail).prefix(1)).uppercased()).font(.subheadline.weight(.semibold))
                .frame(width: tileSize, height: tileSize).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body).lineLimit(subLines).accessibilityIdentifier("shared-title")
                if typeSize.isAccessibilitySize { pill(s.role) }
                Text(sub).font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(subLines).truncationMode(.tail)
                    .accessibilityIdentifier("shared-item-sub")
            }
            Spacer(minLength: 8)
            if !typeSize.isAccessibilitySize { pill(s.role) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    /// Opens the shared items, in memory only. `again`: the opened ones too, for the newest version; one that does not come keeps the copy it had.
    private func openItems(again: Bool) async {
        let rows = shares.shared, ids = Set(rows.map(\.id))
        opened = opened.filter { ids.contains($0.key) }
        tried.formIntersection(ids)
        for s in rows where again || opened[s.id] == nil {
            if let it = await shares.openTitle(s, app: app) { opened[s.id] = it }
            tried.insert(s.id)
        }
    }

    @ViewBuilder private func invitePill(_ r: InviteRow, _ st: InviteStage) -> some View {
        if st == .accepted { InvitePill(text: String(localized: "Waiting", comment: "Invitation: accepted, the owner has not approved yet"), warn: true) }
        else if InviteMap.stuck(r) { InvitePill(text: String(localized: "Approved", comment: "Invitation: the owner approved")) }
        else if st == .expired { InvitePill(text: String(localized: "Expired", comment: "Invitation: no longer valid")) }
        else { pill(r.role) }
    }

    @ViewBuilder private func inviteRow(_ r: InviteRow) -> some View {
        let st = InviteMap.stage(r)
        let sub = InviteMap.rowSub(r, sender: senderLabel(r.inviterEmail))
        let head = HStack(spacing: 12) {
            Image(systemName: "person.2").font(.subheadline).foregroundStyle(t.textSecondary)
                .frame(width: tileSize, height: tileSize).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(InviteMap.rowTitle(r, sender: senderLabel(r.inviterEmail))).font(.body).accessibilityIdentifier("invite-name")
                Text(sub).font(.subheadline).foregroundStyle(t.textSecondary).lineLimit(typeSize.isAccessibilitySize ? nil : 2).accessibilityIdentifier("invite-sub")
                if typeSize.isAccessibilitySize { invitePill(r, st) }
            }
            Spacer(minLength: 8)
            if !typeSize.isAccessibilitySize { invitePill(r, st) }
        }.accessibilityElement(children: .combine)
        if st == .accepted {
            NavigationLink { WaitingInviteView(invite: r).environmentObject(shares).environmentObject(app) } label: { head }
                .accessibilityIdentifier("invite-waiting-\(r.vaultName ?? r.id)")
        } else if InviteMap.stuck(r) {
            // PI-22v's expired row: the head with a grey pill, then a red row under it. Its banner sits above INVITATIONS.
            head.accessibilityIdentifier("invite-row-\(r.vaultName ?? r.id)")
            Button(role: .destructive) { declining = r } label: {
                Label { Text("Decline").foregroundStyle(t.redText) } icon: { Image(systemName: "minus.circle").foregroundStyle(t.textSecondary) }
            }
                .hoverEffect(.highlight)
                .accessibilityLabel(Text("Decline \(r.vaultName ?? InviteMap.rowTitle(r, sender: senderLabel(r.inviterEmail)))", comment: "VoiceOver: decline the invitation to this vault"))
                .accessibilityIdentifier("invite-stuck-decline-\(r.vaultName ?? r.id)")
        } else {
            VStack(alignment: .leading, spacing: 10) {
                head
                if st == .invited {
                    // Side by side as PI-22t draws them; one above the other at the accessibility sizes.
                    let pair = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 12))
                    pair {
                        if InviteWired.decline {
                            QuietButton(title: String(localized: "Decline"), id: "invite-decline-\(r.vaultName ?? r.id)") { declining = r }
                        }
                        if app.mayWrite {
                            PrimaryButton(title: shares.acceptFailed.contains(r.id) ? String(localized: "Try again") : String(localized: "Accept", comment: "Invitation: accept it"), busy: busyInvite == r.id,
                                          id: "invite-accept-\(r.vaultName ?? r.id)") {
                                Task { busyInvite = r.id; await shares.accept(r, app: app); busyInvite = nil }
                            }.disabled(busyInvite != nil)
                        }
                    }
                } else if st == .expired {
                    Text("This invite expired. Ask \(senderLabel(r.inviterEmail)) to invite you again.").font(.subheadline).foregroundStyle(t.textSecondary)
                        .accessibilityIdentifier("invite-expired")
                }
            }
            .accessibilityElement(children: .contain).accessibilityIdentifier("invite-row-\(r.vaultName ?? r.id)")
        }
    }

    private func itemTarget(_ s: SharedItemRow) -> LeaveTarget { .item(s, title: opened[s.id]?.title ?? sharedItem) }
    /// The title of a shared item that is not opened yet.
    private var sharedItem: String { String(localized: "Shared item", comment: "Stands in for the title of a shared item that is still loading") }
    /// One line as the frames draw it; the accessibility sizes wrap instead of cutting the line short.
    private var subLines: Int? { typeSize.isAccessibilitySize ? nil : 1 }

    var body: some View {
        let vaults = shares.sharedVaults
        let several = vaults.count > 1
        let stuck = shares.invites.filter(InviteMap.stuck)
        List {
            if done != nil || shares.inviteNotice != nil || !stuck.isEmpty {
                Section {
                    ForEach(stuck) { r in
                        InviteBanner(kind: .info, icon: "iphone", title: String(localized: "Approved, but this \(BBDevice.word) can't open it"),
                                     text: String(localized: "You accepted on another device or signed out since. Finish it there, or decline and ask \(senderLabel(r.inviterEmail)) to invite you again."),
                                     id: "invite-stuck-\(r.vaultName ?? r.id)")
                    }
                    if let done { NoticeBanner(ok: true, title: done.title, text: done.text, id: "shared-banner") }
                    if let n = shares.inviteNotice { InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id) }
                }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
            }
            if !shares.invites.isEmpty {
                Section {
                    ForEach(shares.invites) { inviteRow($0) }
                } header: { header("INVITATIONS", "shared-section-invites") } footer: {
                    if shares.invites.contains(where: { InviteMap.stage($0) == .invited }) {
                        Text("Accepting doesn't open the vault yet. The owner compares a safety number with you first, then approves.")
                            .accessibilityIdentifier("invite-footnote")
                    }
                }
            }
            if shares.shared.isEmpty && vaults.isEmpty && shares.invites.isEmpty {
                Section {
                    Text("Nothing shared with you yet.").foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).padding(.top, 40)
                        .accessibilityIdentifier("shared-empty")
                }.listRowBackground(Color.clear)
            }
            if !vaults.isEmpty {
                if several {
                    ForEach(vaults) { v in
                        Section {
                            vaultRow(v)
                            leaveVaultButton(v)
                        } header: { if v.id == vaults[0].id { header("VAULTS", "shared-section-vaults") } }
                        footer: { if v.id == vaults.last?.id { Text(footnote).accessibilityIdentifier("shared-footnote") } }
                    }
                } else {
                    Section { vaultRow(vaults[0]) } header: { header("VAULTS", "shared-section-vaults") }
                }
            }
            if !shares.shared.isEmpty {
                Section {
                    ForEach(shares.shared, id: \.id) { s in
                        itemRow(s)
                            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                Button(role: .destructive) { leaving = itemTarget(s) } label: { Label("Leave", systemImage: "minus.circle") }
                            }
                            .contextMenu { Button(role: .destructive) { leaving = itemTarget(s) } label: { Label("Leave", systemImage: "minus.circle") } }
                    }
                } header: { header("ITEMS", "shared-section-items") }
            }
            if vaults.count == 1 {
                Section {
                    leaveVaultButton(vaults[0]).frame(maxWidth: .infinity, alignment: .center)
                } footer: { Text(footnote).accessibilityIdentifier("shared-footnote") }
            }
        }
        .listStyle(.insetGrouped)
        .bbColumn(680)
        .navigationTitle("Shared with me").navigationBarTitleDisplayMode(.large)
        .bbSheet(item: $declining) { r in DeclineSheet(invite: r).environmentObject(app).environmentObject(shares).environment(\.theme, t).bbSheetSize() }
        .refreshable { shares.finishFailed = [:]; shares.inviteNotice = nil; await app.loadVaults(); await shares.refresh(app: app); await openItems(again: true) }
        // Travel mode went on from another tab: what it hides is not listed while the next read still runs.
        .onReceive(SharedItems.shared.listed) { ids in
            guard shares.shared.contains(where: { !ids.contains($0.shareId) }) else { return }
            shares.shared.removeAll { !ids.contains($0.shareId) }
            opened = opened.filter { ids.contains($0.key) }
        }
        .bbSheet(item: $leaving) { target in
            LeaveSheet(target: target, run: {
                switch target {
                case .item(let r, _): return await shares.leaveItem(r, app: app)
                case .vault(let v, _): return await shares.leaveVault(v, app: app)
                }
            }, onDone: { title, text in done = (title, text) })
            .environment(\.theme, t)
            .bbSheetSize()
        }
        .task(id: shares.invites.filter { InviteMap.stage($0) == .accepted }.map(\.id)) {
            // Invitations: read them, finish approved ones, and look again while any is waiting for the owner.
            // Keyed by the waiting ids: accepting an invite here restarts the loop that had already ended.
            while !Task.isCancelled {
                await shares.refreshInvites(app: app)
                if !InviteDebug.stageIsOff || !shares.invites.contains(where: { InviteMap.stage($0) == .accepted }) { break }
                try? await Task.sleep(nanoseconds: 4_000_000_000)
            }
        }
        .task {
            #if DEBUG
            if InviteDebug.recipientStage == "decline" { try? await Task.sleep(nanoseconds: 800_000_000); declining = shares.invites.first }
            #endif
            await shares.refresh(app: app)
            await openItems(again: false)
        }
    }
}

extension ShareModel {
    /// Emails to show as avatars on a row: other vault members, plus anyone this item was just shared to.
    func avatars(for itemId: String, me: String) -> [String] {
        // Only a vault with more than one member shows member avatars.
        var out = members.count > 1 ? members.map(\.email).filter { !$0.isEmpty && $0.lowercased() != me.lowercased() } : []
        for e in sharedOut[itemId] ?? [] where !out.contains(e) { out.append(e) }
        return out
    }
}

// MARK: whole-vault invites (PI-21m..21x owner, PI-22t..22z recipient)

struct InviteNotice: Equatable {
    enum Kind { case ok, err, info, warn }
    var kind: Kind
    var title: String
    var text: String
    var id: String
}

#if DEBUG
/// DEBUG stages for the frames that need a state the real flow reaches only with two accounts and time:
/// SIMCTL_CHILD_BB_DEBUG_INVITES=<name>. Recipient (Shared with me): list waiting expired acceptfail decline approved cancelled.
/// Owner (the Whole vault share sheet, name each o-<stage>): send waiting accepted compare match mismatch approved verified declined expired fail cancel.
enum InviteDebug {
    static var stage: String? { ProcessInfo.processInfo.environment["BB_DEBUG_INVITES"] }
    /// Owner stages are named o-<stage> (o-send, o-waiting, ...); anything else is a recipient stage.
    static var ownerStage: String? { stage.flatMap { $0.hasPrefix("o-") ? String($0.dropFirst(2)) : nil } }
    static var recipientStage: String? { stage.flatMap { $0.hasPrefix("o-") ? nil : $0 } }
    static let digits = "52817 09364 71450 38926 64103 15782 90437 27659 83015 46298 12574 69831"
    static func recipientRows() -> [InviteRow] {
        let a = InviteRow(id: "dbg-1", vaultId: "dbg-v1", vaultName: "Design reviews", role: "editor", inviterEmail: "noor@kestrel.io", status: "pending", inviterId: "dbg-u1", createdAt: "2026-11-22T10:00:00Z")
        let b = InviteRow(id: "dbg-2", vaultId: "dbg-v2", vaultName: "Ops handbook", role: "viewer", inviterEmail: "omar@kestrel.io", status: "pending", inviterId: "dbg-u2", createdAt: "2026-11-23T10:00:00Z")
        switch stage {
        case "waiting": return [InviteRow(id: "dbg-1", vaultId: "dbg-v1", vaultName: "Design reviews", role: "editor", inviterEmail: "noor@kestrel.io", status: "accepted", inviterId: "dbg-u1", acceptedHere: true, createdAt: "2026-11-22T10:00:00Z")]
        case "expired": return [InviteRow(id: "dbg-1", vaultId: "dbg-v1", vaultName: "Design reviews", role: "editor", inviterEmail: "noor@kestrel.io", status: "expired", inviterId: "dbg-u1", createdAt: "2026-11-01T10:00:00Z"), b]
        case "approved", "cancelled": return [b]
        default: return [a, b]
        }
    }
}
#endif

extension ShareModel {
    static func isOffline(_ m: String) -> Bool { m == offlineMessage }
    /// The same value as AppModel.message returns for a network error.
    static let offlineMessage = String(localized: "You're offline. Check your connection and try again.")

    // MARK: recipient

    /// Reads the account's invites; finishes any this device accepted and the owner approved; spots cancelled ones.
    func refreshInvites(app: AppModel) async {
        let s = app.session
        #if DEBUG
        if let st = InviteDebug.recipientStage {
            invites = InviteMap.recipientList(InviteDebug.recipientRows())
            SharedGate.invites = invites.count
            if st == "waiting" { inviteNumbers["dbg-1"] = InviteDebug.digits }
            if st == "acceptfail" { acceptFailed = ["dbg-1"]; inviteNotice = InviteNotice(kind: .err, title: "Couldn't accept Design reviews", text: Self.acceptOffline, id: "invite-notice") }
            if st == "approved" { inviteNotice = InviteNotice(kind: .ok, title: "Design reviews is shared with you", text: "noor@kestrel.io approved. Its 23 items are on this \(BBDevice.word) now.", id: "invite-notice") }
            if st == "cancelled" { inviteNotice = InviteNotice(kind: .info, title: "noor@kestrel.io cancelled the invite", text: "Nothing was shared. Design reviews is no longer in your invitations; only they can invite you again.", id: "invite-notice") }
            return
        }
        #endif
        let j: String? = await Task.detached { try? s.invites() }.value
        guard app.session === s, let j, let rows = try? Decode.invites(j) else { return }
        var finished: InviteRow?
        for r in InviteMap.toFinish(rows, skipping: Set(finishFailed.keys)) {
            let fail: (shown: String, raw: String)? = await Task.detached { do { try s.finishInvite(inviteId: r.id); return nil } catch { return (AppModel.message(error), AppModel.message(error) + " \(error)") } }.value
            if let fail {
                let err = fail.shown
                if let m = InviteMap.finishFailure(fail.raw, sender: senderLabel(r.inviterEmail)) {
                    finishFailed[r.id] = m.text
                    inviteNotice = InviteNotice(kind: .warn, title: m.title, text: m.text, id: "invite-notice")
                } else if Self.isOffline(err) {
                    inviteNotice = InviteNotice(kind: .err, title: String(localized: "Couldn't open the shared vault"), text: Self.acceptOffline, id: "invite-notice")
                } else {
                    finishFailed[r.id] = err
                    inviteNotice = InviteNotice(kind: .err, title: String(localized: "Couldn't open the shared vault"), text: err, id: "invite-notice")
                }
            } else { finished = r; waitingSeen[r.id] = nil; finishFailed[r.id] = nil }
        }
        await app.savePeersIfDirty()
        if let f = finished {
            await app.loadVaults()
            await refresh(app: app)
            let name = f.vaultName ?? sharedVaults.first { $0.vaultId == f.vaultId }?.name ?? String(localized: "The vault", comment: "Stands in for a vault's name at the start of a sentence")
            let who = senderLabel(f.inviterEmail)
            let text = vaultCounts[f.vaultId].map { bbPlural(LocalizedStringResource("\(who) approved. ^[\($0) item](inflect: true) on this \(BBDevice.word) now.", comment: "The first value is an email address")) }
                ?? String(localized: "\(who) approved. It is on this \(BBDevice.word) now.", comment: "The value is an email address")
            inviteNotice = InviteNotice(kind: .ok, title: String(localized: "\(name) is shared with you", comment: "The value is a vault's name"), text: text, id: "invite-notice")
        }
        let vaultIds = Set(sharedVaults.map(\.vaultId))
        let cancelled = InviteMap.cancelled(before: waitingSeen, now: rows, vaultIds: vaultIds)
        if let c = cancelled.first {
            let who = senderLabel(c.inviterEmail), name = c.vaultName ?? String(localized: "The vault", comment: "Stands in for a vault's name at the start of a sentence")
            inviteNotice = InviteNotice(kind: .info, title: String(localized: "\(who) cancelled the invite", comment: "The value is an email address"), text: String(localized: "Nothing was shared. \(name) is no longer in your invitations; only they can invite you again."), id: "invite-notice")
            for c in cancelled { waitingSeen[c.id] = nil }
        }
        let open = InviteMap.recipientList(rows, finishFailed: Set(finishFailed.keys))
        for r in open where r.acceptedHere && InviteMap.stage(r) == .accepted { waitingSeen[r.id] = r }
        invites = open
        SharedGate.invites = open.count
        // The number to read out: the inviter's, the same on both sides.
        for r in open where r.acceptedHere && !r.inviterId.isEmpty && inviteNumbers[r.id] == nil {
            let uid = r.inviterId
            let sj: String? = await Task.detached { try? s.safety(userId: uid) }.value
            if let sj, let si = try? Decode.safety(sj) { inviteNumbers[r.id] = si.digits }
        }
    }

    static var acceptOffline: String { String(localized: "Pass couldn't reach Beebeeb. Nothing changed: the invite is still here. Try again when you're online.") }

    func accept(_ r: InviteRow, app: AppModel) async {
        let s = app.session, id = r.id
        let err: String? = await Task.detached { do { try s.acceptInvite(id: id); return nil } catch { return AppModel.message(error) } }.value
        let name = r.vaultName ?? String(localized: "this vault", comment: "Stands in for a vault's name inside a sentence")
        if let err {
            acceptFailed.insert(id)
            inviteNotice = InviteNotice(kind: .err, title: String(localized: "Couldn't accept \(name)", comment: "The value is a vault's name"), text: Self.isOffline(err) ? Self.acceptOffline : err, id: "invite-notice")
            return
        }
        acceptFailed.remove(id); inviteNotice = nil
        await app.savePeersIfDirty()
        await refreshInvites(app: app)
    }

    /// Declines an invitation (core also forgets this client's record). Nothing changes locally unless the call worked.
    func decline(_ r: InviteRow, app: AppModel) async -> LeaveOutcome {
        #if DEBUG
        if InviteDebug.recipientStage != nil { invites.removeAll { $0.id == r.id }; SharedGate.invites = invites.count; return .done }
        #endif
        let s = app.session, id = r.id
        let err: String? = await Task.detached { do { try s.declineInvite(id: id); return nil } catch { return AppModel.message(error) } }.value
        if let err { return .failed(Self.isOffline(err) ? Self.acceptOffline : err) }
        await app.savePeersIfDirty()
        acceptFailed.remove(id); waitingSeen[id] = nil; inviteNotice = nil
        return .done
    }

    // MARK: owner

    /// Clears the owner-side bag when `vault` is not the one it was filled for. Returns whether it cleared.
    @discardableResult
    func scopeOwner(to vault: String) -> Bool {
        guard ownerVault != vault else { return false }
        let had = ownerVault != nil
        ownerVault = vault
        invitesRead = false; pendingEmail = nil
        guard had else { return false }
        vaultInvites = []; ownerSeen = [:]; gone = []; ownerNotice = nil; leftBehind = []
        return true
    }

    /// Returns whether the list of members was read.
    @discardableResult
    func refreshOwner(app: AppModel, vault: String) async -> Bool {
        let s = app.session
        scopeOwner(to: vault)
        #if DEBUG
        if let st = InviteDebug.ownerStage { stageOwner(st, vault: vault, app: app); return true }
        #endif
        if membersVault != vault { members = []; membersVault = vault }   // never the people of another vault
        membersFailed = false
        sentTo = KeyStore().sentTo   // another screen may have written meanwhile
        let typed = pendingEmail   // only an invite that was sent before this read is in it
        let r: (String?, String?, String?) = await Task.detached { (try? s.vaultInvites(vaultId: vault), try? s.members(vaultId: vault), try? s.peersList()) }.value
        await app.savePeersIfDirty()
        guard ownerVault == vault else { return false }
        let read = r.1.flatMap { try? Decode.members($0) }
        if let read { members = read; membersVault = vault }
        membersFailed = read == nil
        pinList = CompareCodec.pins(r.2)
        await readLeftBehind(app: app, vault: vault, members: read)
        guard let j = r.0, let rows = try? Decode.invites(j) else { return read != nil && membersVault == vault }
        let known = Set(vaultInvites.map(\.id))
        if let e = typed {
            // No new row: the person was in the vault or invited already.
            if invitesRead, let fresh = rows.first(where: { !known.contains($0.id) }) { keepSent(fresh.id, e) }
            pendingEmail = nil
        }
        invitesRead = true
        let g = InviteMap.gone(before: ownerSeen, now: rows, memberIds: Set(members.map(\.userId)))
        for x in g where !gone.contains(where: { $0.id == x.id }) { gone.append(x); ownerSeen[x.id] = nil }
        for x in rows { ownerSeen[x.id] = x }
        vaultInvites = rows
        if let x = g.first {
            let title = ownerEmail(x).map { String(localized: "\($0) declined your invite", comment: "The value is an email address") }
                ?? String(localized: "An invite was declined", comment: "Invite: an open invite whose address is not known was declined")
            ownerNotice = InviteNotice(kind: .info, title: title, text: String(localized: "Nothing was shared. You can invite them again."), id: "owner-notice")
        }
        return read != nil && membersVault == vault   // `refresh` may have put the people of another vault there meanwhile
    }

    /// The address of a person whose user id is known: from the vault's members, else from this iPhone's pins.
    func knownEmail(_ userId: String, vault: String) -> String? {
        guard !userId.isEmpty else { return nil }
        if membersVault == vault, let m = members.first(where: { $0.userId == userId }), !m.email.isEmpty { return m.email }
        if let p = pinList.first(where: { $0.userId == userId && !$0.email.isEmpty }) { return p.email }
        return nil
    }

    /// The address an invite was typed for: this session's record, else a pin by the invitee's id; nil when not known.
    func ownerEmail(_ r: InviteRow) -> String? {
        if let e = sentTo[r.id], !e.isEmpty { return e }
        if !r.inviteeId.isEmpty, let p = pinList.first(where: { $0.userId == r.inviteeId && !$0.email.isEmpty }) { return p.email }
        return nil
    }

    /// An open invite without an address is "Invite sent by {manager}" or "Invite sent".
    func ownerLabel(_ r: InviteRow) -> String {
        if let e = ownerEmail(r) { return e }
        let manager = !r.inviterEmail.isEmpty ? r.inviterEmail : knownEmail(r.inviterId, vault: r.vaultId)
        if let manager, !manager.isEmpty {
            return String(localized: "Invite sent by \(manager)", comment: "Share sheet: an open invite whose address is not known; the value is the email address of the manager who sent it")
        }
        return String(localized: "Invite sent", comment: "Share sheet: an open invite whose address is not known")
    }

    /// Who an invite is for inside a sentence or a sheet heading.
    func ownerPerson(_ r: InviteRow) -> String {
        ownerEmail(r) ?? String(localized: "The person you invited", comment: "Invite: the recipient of an open invite whose address is not known")
    }

    // MARK: taking back

    enum RemoveOutcome {
        case done
        /// Out of the vault, but `left` items shared one by one stayed (nil: that could not be checked). `plan`: refused by the plan.
        case half(left: Int?, plan: Bool)
        case failed(String)
    }
    struct ReadFailure: Error { let text: String; let offline: Bool }

    /// Why taking back failed. It never promises that nothing changed: an answer can get lost on the way.
    nonisolated static func takeBackReason(_ e: Error) -> String {
        if AppModel.refusedByPlan(rawShareError(e)) { return String(localized: "Taking this back needs a Beebeeb plan right now.") }
        let m = AppModel.message(e)
        if m == AppModel.offlineCopy { return String(localized: "Pass couldn't reach Beebeeb. Try again when you're online.") }
        return m == AppModel.calm("") ? AppModel.tryAgainCopy : m
    }

    /// A 404 counts as done: an earlier try did it already.
    nonisolated private static func gone(_ work: () throws -> Void) throws {
        do { try work() } catch { guard rawShareError(error).contains("http 404") else { throw error } }
    }

    /// Where `sentTo` keeps the address of a person who is being taken out of a vault, until nothing of it is left with them.
    private static func leftKey(_ vault: String) -> String { "removed:\(vault):" }

    /// The people of one item, and the avatars on its row with them.
    func itemShares(app: AppModel, vault: String, item: String) async -> Result<[SentShare], ReadFailure> {
        let s = app.session
        let r: Result<[SentShare], ReadFailure> = await Task.detached {
            do { return .success(try SentShare.list(try s.allItemShares()).filter { $0.vaultId == vault && $0.itemId == item }) }
            catch { let m = Self.takeBackReadReason(error); return .failure(ReadFailure(text: m, offline: m == AppModel.offlineCopy)) }
        }.value
        if case .success(let list) = r { sharedOut[item] = list.map(\.recipientEmail).filter { !$0.isEmpty } }
        return r
    }

    nonisolated private static func takeBackReadReason(_ e: Error) -> String {
        let m = AppModel.message(e)
        return m == AppModel.calm("") ? AppModel.tryAgainCopy : m
    }

    /// Takes one item share back. Nil when it is gone, else why not.
    func stopSharing(_ x: SentShare, app: AppModel) async -> String? {
        let s = app.session, id = x.shareId
        return await Task.detached {
            do { try Self.gone { try s.revokeItemShare(shareId: id) }; return nil } catch { return Self.takeBackReason(error) }
        }.value
    }

    /// Takes a person out of the vault, and with it every item of it that was shared with them one by one.
    func removeMember(vaultId: String, userId: String, email: String, app: AppModel) async -> RemoveOutcome {
        let s = app.session
        keepSent(Self.leftKey(vaultId) + userId, email)
        let failed: String? = await Task.detached {
            do { try s.removeMember(vaultId: vaultId, userId: userId); return nil } catch { return Self.takeBackReason(error) }
        }.value
        if let failed {
            // The answer may have been lost, and a 404 is an earlier try that worked or a vault that travel mode hides:
            // only a fresh list without them says that they are out.
            let read = await refreshOwner(app: app, vault: vaultId)
            guard read, !members.contains(where: { $0.userId == userId }) else { return .failed(failed) }
        } else if membersVault == vaultId {
            members.removeAll { $0.userId == userId }
        }
        return await revokeLeft(vaultId: vaultId, userId: userId, email: email, app: app)
    }

    /// Takes back what a person who is out of the vault still has of it.
    func revokeLeft(vaultId: String, userId: String, email: String, app: AppModel) async -> RemoveOutcome {
        let s = app.session
        let r: (left: Int?, plan: Bool, items: [String]) = await Task.detached {
            var left = 0, plan = false, items: [String] = []
            do {
                let list = try SentShare.list(try s.memberItemShares(vaultId: vaultId, userId: userId))
                for (i, x) in list.enumerated() {
                    do { try Self.gone { try s.revokeItemShare(shareId: x.shareId) }; items.append(x.itemId) } catch {
                        left += 1
                        plan = plan || AppModel.refusedByPlan(rawShareError(error))
                        if AppModel.message(error) == AppModel.offlineCopy { left += list.count - i - 1; break }   // the rest would fail too
                    }
                }
                return (left, plan, items)
            } catch { return (nil, AppModel.refusedByPlan(rawShareError(error)), items) }
        }.value
        for i in r.items { sharedOut[i]?.removeAll { $0.caseInsensitiveCompare(email) == .orderedSame } }
        let read = await refreshOwner(app: app, vault: vaultId)
        if read, members.contains(where: { $0.userId == userId }) { return .failed(AppModel.tryAgainCopy) }
        guard r.left == 0 else { return .half(left: r.left, plan: r.plan) }
        // Travel mode hides a vault and the shares of its items: "nothing left" counts only when the vault itself could be read.
        guard read else { return .half(left: nil, plan: r.plan) }
        keepSent(Self.leftKey(vaultId) + userId, nil)
        leftBehind.removeAll { $0.userId == userId }
        return .done
    }

    /// Fills `leftBehind` from what is still shared. `members` nil: that list could not be read.
    private func readLeftBehind(app: AppModel, vault: String, members now: [VaultMember]?) async {
        let prefix = Self.leftKey(vault)
        if let now { for m in now where sentTo[prefix + m.userId] != nil { keepSent(prefix + m.userId, nil) } }   // still in the vault: nothing is half done
        let known = Set(members.map(\.userId))
        let marks = sentTo.filter { $0.key.hasPrefix(prefix) && !known.contains(String($0.key.dropFirst(prefix.count))) }
        guard !marks.isEmpty else { leftBehind = []; return }
        let s = app.session
        let all: [SentShare]? = await Task.detached { try? SentShare.list(try s.allItemShares()) }.value
        guard ownerVault == vault else { return }
        var out: [LeftPerson] = []
        for (key, email) in marks {
            let user = String(key.dropFirst(prefix.count))
            let n = all.map { $0.filter { $0.vaultId == vault && $0.recipientId == user }.count }
            // With the people unread the vault may be hidden, and its shares with it: "none" says nothing then.
            if n == 0, now != nil { keepSent(key, nil) } else { out.append(LeftPerson(userId: user, email: email, count: n == 0 ? nil : n)) }
        }
        leftBehind = out.sorted { $0.email < $1.email }
    }

    /// The safety number for the invitee of an accepted invite.
    func inviteeSafety(_ r: InviteRow, app: AppModel) async -> CompareInfo? {
        let s = app.session, uid = r.inviteeId
        #if DEBUG
        if InviteDebug.ownerStage != nil { return CompareInfo(digits: "37104 58219 90426 13857 62093 48715 20964 75318 04682 91537 36240 85071", keyFp: "dbg", userId: nil, changed: false, comparedOn: nil) }
        #endif
        let j: String? = await Task.detached { try? s.safety(userId: uid) }.value
        guard let j, let si = try? Decode.safety(j) else { return nil }
        return CompareInfo(digits: si.digits, keyFp: si.keyFp, userId: uid, changed: false, comparedOn: nil)
    }

    func approve(_ r: InviteRow, info: CompareInfo, app: AppModel) async -> ShareOutcome {
        let s = app.session, vault = r.vaultId, id = r.id, email = sentTo[r.id] ?? ""
        #if DEBUG
        if let st = InviteDebug.ownerStage { return st == "fail" ? .failed(Self.offlineMessage) : .done }
        #endif
        return await Task.detached {
            do {
                if info.changed, let u = info.userId { try s.peerRepin(email: email, userId: u, compared: true, keyFp: info.keyFp) }
                try s.approveInvite(vaultId: vault, inviteId: id, email: email, compared: true, keyFp: info.keyFp)
                return .done
            } catch {
                // Read the raw answer: the compare code carries the digits, which the sentence hides.
                if let o = CompareCodec.outcome(for: rawShareError(error), pin: nil) {
                    // A key the pin store does not hold yet comes back as a compare; carry the invitee for a later re-pin.
                    if case .compare(var i) = o, i.changed { i.userId = i.userId ?? r.inviteeId; return .compare(i) }
                    return o
                }
                return .failed(AppModel.message(error))
            }
        }.value
    }

    /// The owner cancels a pending or accepted invite; the invitee's row goes away on their next refresh.
    func cancelInvite(_ r: InviteRow, app: AppModel) async -> LeaveOutcome {
        #if DEBUG
        if InviteDebug.ownerStage != nil { vaultInvites.removeAll { $0.id == r.id }; return .done }
        #endif
        let s = app.session, vault = r.vaultId, id = r.id
        let err: String? = await Task.detached { do { try s.cancelInvite(vaultId: vault, inviteId: id); return nil } catch { return AppModel.message(error) } }.value
        if let err { return .failed(Self.isOffline(err) ? String(localized: "You're offline. Nothing changed: the invite is still there. Try again when you're online.") : err) }
        keepSent(id, nil); ownerSeen[id] = nil; ownerNotice = nil
        return .done
    }

    #if DEBUG
    func stageOwner(_ st: String, vault: String, app: AppModel) {
        let me = VaultMember(userId: "me", email: app.email.isEmpty ? "anna@northwind.studio" : app.email, role: "owner")
        func inv(_ status: String) -> InviteRow { InviteRow(id: "dbg-o", vaultId: vault, role: "editor", status: status, inviteeId: status == "pending" ? "" : "dbg-i") }
        keepSent("dbg-o", "lena@kestrel.io")
        members = [me]; membersVault = vault; membersFailed = false; leftBehind = []; gone = []; ownerNotice = nil
        switch st {
        case "waiting", "cancel": vaultInvites = [inv("pending")]
        case "accepted", "compare", "match", "mismatch", "verified", "fail": vaultInvites = [inv("accepted")]
        case "approved":
            vaultInvites = []
            members = [me, VaultMember(userId: "dbg-i", email: "lena@kestrel.io", role: "editor")]
            ownerNotice = InviteNotice(kind: .ok, title: "lena@kestrel.io can now open Northwind Studio", text: "Approved. The vault was re-encrypted for them; Beebeeb can't read it.", id: "owner-notice")
        case "declined":
            vaultInvites = []; gone = [inv("declined")]
            ownerNotice = InviteNotice(kind: .info, title: "lena@kestrel.io declined your invite", text: "Nothing was shared. You can invite them again.", id: "owner-notice")
        case "expired":
            vaultInvites = []; gone = [inv("expired")]
            ownerNotice = InviteNotice(kind: .info, title: "lena@kestrel.io's invite expired", text: "Nothing was shared. You can invite them again.", id: "owner-notice")
        default: vaultInvites = []
        }
    }
    #endif
}

/// An item this account shared with one person (core's `my_item_shares`).
struct SentShare: Decodable, Identifiable, Hashable, Sendable {
    let shareId: String
    let vaultId: String
    let itemId: String
    let role: String
    let recipientId: String
    /// Empty when this iPhone never pinned that person.
    let recipientEmail: String
    /// The user id of the person who shared this item from a vault of this account (another admin or owner), when that is not the owner.
    var sharedBy: String? = nil
    var id: String { shareId }
    enum CodingKeys: String, CodingKey {
        case role, shareId = "share_id", vaultId = "vault_id", itemId = "item_id", recipientId = "recipient_id", recipientEmail = "recipient_email", sharedBy = "shared_by"
    }
    static func list(_ json: String) throws -> [SentShare] { try JSONDecoder().decode([SentShare].self, from: Data(json.utf8)) }
}

/// Out of the vault, but still with items of it that were shared one by one (PI-27h).
struct LeftPerson: Identifiable, Hashable {
    let userId: String
    let email: String
    let count: Int?   // nil: it could not be read
    var id: String { userId }
}

/// Banner for invite news: green (done), red (error), grey (info, with a clock when waiting) or amber (needs you).
/// An empty title or text leaves that line out.
struct InviteBanner: View {
    @Environment(\.theme) private var t
    let kind: InviteNotice.Kind
    var icon: String?
    let title: String
    let text: String
    let id: String
    var body: some View {
        let sym = icon ?? { switch kind { case .ok: return "checkmark"; case .err: return "exclamationmark.circle"; case .info: return "info.circle"; case .warn: return "shield" } }()
        let c: Color = { switch kind { case .ok: return t.green; case .err: return t.redText; case .info: return t.textSecondary; case .warn: return t.accentDeep } }()
        let bg: Color = { switch kind { case .ok: return t.green.opacity(0.16); case .err: return t.red.opacity(0.16); case .info: return t.tile; case .warn: return t.accent.opacity(0.28) } }()
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: sym).font(.subheadline.weight(.semibold)).foregroundStyle(c).padding(.top, 2).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                if !title.isEmpty { Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(t.text).fixedSize(horizontal: false, vertical: true) }
                if !text.isEmpty { Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true) }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
        .background(bg, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

private var pendingWord: String { String(localized: "Pending", comment: "Invite: sent, not accepted yet") }

/// A grey "pill" label (Pending, To approve, Declined, Can edit, Owner, you).
private struct InvitePill: View {
    @Environment(\.theme) private var t
    let text: String
    var warn = false
    var ok = false
    var body: some View {
        let c: Color = warn ? t.accentDeep : ok ? t.greenText : t.textSecondary
        Text(text).font(.caption.weight(.medium)).foregroundStyle(c).padding(.horizontal, 8).padding(.vertical, 3)
            .background(warn ? t.accent.opacity(0.28) : ok ? t.green.opacity(0.16) : t.badge, in: Capsule())
    }
}

/// The quiet red button at the end of a person's row: "Remove", "Stop sharing", "Try again".
private struct PersonAction {
    let title: String
    /// The same with the address, for VoiceOver.
    let label: String
    let id: String
    var busy = false
    let run: () -> Void
}

private struct PersonLine: View {
    @Environment(\.theme) private var t
    @ScaledMetric private var avatar: CGFloat = 34
    let initial: String
    let title: String
    var sub: String?
    var pill: InvitePill?
    var compact = false   // PI-21o: rows as tall as their text, no minimum
    var tint: Color?      // PI-21o: the frame tints each person's avatar; nil keeps the plain tile
    var role: String?     // PI-27: a row with an action has the role on its second line, not as a pill
    var action: PersonAction?
    @Environment(\.dynamicTypeSize) private var typeSize
    /// An address is never cut; it may break after the @.
    private var breakable: String { title.replacingOccurrences(of: "@", with: "@\u{200B}") }
    var body: some View {
        let big = typeSize.isAccessibilitySize   // no avatar; the pill or the action goes under the address
        HStack(spacing: 12) {
            if !big {
                Text(initial.uppercased()).font(.subheadline.weight(.semibold)).foregroundStyle(tint == nil ? t.text : Color.black.opacity(0.85))
                    .frame(width: avatar, height: avatar).background(tint ?? t.tile, in: Circle()).accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: breakable).font(.body).fixedSize(horizontal: false, vertical: true).accessibilityLabel(Text(verbatim: title))
                if let action, !big {
                    HStack(spacing: 8) { lines; Spacer(minLength: 0); button(action) }
                } else {
                    lines
                    if big, let pill { pill }
                    if big, let action { button(action).padding(.top, 6) }
                }
            }
            Spacer(minLength: action == nil ? 8 : 0)
            if !big, let pill { pill }
        }.padding(.horizontal, 14).padding(.vertical, compact ? 4 : 10).frame(minHeight: compact ? nil : 56)
            .accessibilityElement(children: action == nil ? .combine : .contain)
    }

    private var lines: some View {
        VStack(alignment: .leading, spacing: 1) {
            if let role { Text(role) }
            if let sub { Text(sub) }
        }.font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
    }

    private func button(_ a: PersonAction) -> some View {
        Button(role: .destructive, action: a.run) {
            HStack(spacing: 6) {
                if a.busy { ProgressView().controlSize(.small) }
                Text(a.title).font(.subheadline.weight(.medium)).fixedSize(horizontal: false, vertical: true)
            }.redWords(busy: a.busy)
                .padding(.vertical, 11).contentShape(Rectangle())
        }
        .buttonStyle(.plain).hoverEffect(.highlight).disabled(a.busy).padding(.vertical, -11)   // drawn as high as its words, touched over 44
        .accessibilityLabel(Text(verbatim: a.label)).accessibilityIdentifier(a.id)
    }
}

/// A card's only row while its people are read (PI-29c).
private struct LoadingLine: View {
    @Environment(\.theme) private var t
    let id: String
    var body: some View {
        HStack(spacing: 10) {
            ProgressView().accessibilityHidden(true)
            Text("Loading").font(.body).foregroundStyle(t.textSecondary)
        }
        .padding(.horizontal, 14).padding(.vertical, 10).frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// Whose access is taken back: a person of the vault, or a person who has one item.
private struct TakeBackTarget {
    let email: String?   // nil: not known
    let role: String
    let item: Bool
}

/// PI-27b..27e, PI-28b..28d: first the password, then the question. What came of it stands on the page behind it.
private struct TakeBackSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    let target: TakeBackTarget
    let run: () async -> Void
    @State private var password = ""
    @State private var error: String?
    @State private var checked = false
    @State private var working = false

    private var question: String {
        let who = target.email ?? thisPerson
        return target.item ? String(localized: "Stop sharing with \(who)?", comment: "The value is an email address") : String(localized: "Remove \(who)?", comment: "The value is an email address")
    }

    var body: some View {
        ConfirmSheet(title: target.item ? String(localized: "Stop sharing") : String(localized: "Remove access"), cancel: String(localized: "Cancel"), cancelId: "take-back-cancel", busy: working, dismiss: { dismiss() }) {
            if checked {
                SheetHeading(title: question,
                             sub: target.item ? String(localized: "They can no longer open this item. They may have copied what they saw, so change the password if it matters.")
                                 : String(localized: "They can no longer open this vault. They may have copied what they saw, so change passwords that matter."), id: "take-back-heading")
            } else {
                inviteCard(t) {
                    PersonLine(initial: String((target.email ?? unknownPerson).prefix(1)), title: target.email ?? unknownPerson, pill: InvitePill(text: roleWord(target.role), ok: true))
                }
                VStack(alignment: .leading, spacing: 6) {
                    BBField(label: String(localized: "Your password"), icon: "lock", text: $password, secure: true, id: "take-back-password", onSubmit: check) { EmptyView() }
                        .textContentType(.password)
                        .overlay(alignment: .bottom) {
                            if error != nil, !typeSize.isAccessibilitySize { RoundedRectangle(cornerRadius: Radius.xl).stroke(t.redText, lineWidth: 1.5).frame(height: 46).allowsHitTesting(false) }
                        }
                        .onChange(of: password) { _, _ in error = nil }
                    Text(error ?? String(localized: "Asked again because this changes who can read it.")).font(.footnote).foregroundStyle(error == nil ? t.textSecondary : t.redText)
                        .fixedSize(horizontal: false, vertical: true).padding(.leading, 4).accessibilityIdentifier(error == nil ? "take-back-hint" : "take-back-error")
                }
            }
        } bottom: {
            if checked {
                DestructiveButton(title: target.item ? String(localized: "Stop sharing") : String(localized: "Remove"), busy: working, id: "take-back-confirm") {
                    Task { working = true; await run(); working = false; dismiss() }
                }
            } else {
                PrimaryButton(title: String(localized: "Continue"), busy: working, id: "take-back-continue", action: check).disabled(password.isEmpty)
            }
        }
        .interactiveDismissDisabled(working)
    }

    private func check() {
        guard !password.isEmpty, !working else { return }
        let s = app.session, pw = password
        working = true; error = nil
        Task {
            let failed: Error? = await Task.detached { do { _ = try s.stepUp(password: pw); return nil } catch { return error } }.value
            working = false
            guard let failed else { password = ""; checked = true; return }
            let m = AppModel.message(failed)
            let words = PasswordCheck.isWrongPassword(failed) ? String(localized: "Wrong password.")
                : m == AppModel.offlineCopy ? String(localized: "Pass couldn't reach Beebeeb. Try again when you're online.") : m
            error = words
            UIAccessibility.post(notification: .announcement, argument: words)
        }
    }
}

/// PI-21o: the board's avatar tints, one per person by their place in the list (pink, then beige, as the frame draws them).
private func personTint(_ index: Int, dark: Bool) -> Color {
    let light: [(Double, Double, Double)] = [(247, 203, 202), (231, 217, 189)]
    let night: [(Double, Double, Double)] = [(205, 147, 146), (188, 168, 128)]
    let c = (dark ? night : light)[index % 2]
    return Color(.sRGB, red: c.0 / 255, green: c.1 / 255, blue: c.2 / 255, opacity: 1)
}

private func inviteCard<C: View>(_ t: Theme, @ViewBuilder _ c: () -> C) -> some View {
    VStack(spacing: 0, content: c)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .clipShape(RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
}

/// The Whole vault row at the top of the invite sheets (PI-21m, PI-21q).
private struct VaultCard: View {
    @Environment(\.theme) private var t
    @ScaledMetric private var avatar: CGFloat = 34
    @ScaledMetric private var tile: CGFloat = 32
    @Environment(\.dynamicTypeSize) private var typeSize
    let name: String
    let items: Int
    var role: String?
    var person: (initial: String, email: String, sub: String)?
    var body: some View {
        inviteCard(t) {
            HStack(spacing: 12) {
                Image(systemName: "building.2").font(.subheadline).foregroundStyle(t.textSecondary).frame(width: tile, height: tile)
                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg)).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(name).font(.body).accessibilityIdentifier("invite-vault-name")
                    Text("Whole vault · ^[\(items) item](inflect: true)", comment: "Share sheet: the whole vault is shared; the value is how many items it holds").font(.subheadline).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 8)
                if let role { InvitePill(text: roleWord(role)) }
            }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60).accessibilityElement(children: .combine)
            if let p = person {
                Divider().overlay(t.separator).padding(.leading, 58)
                HStack(spacing: 12) {
                    Text(p.initial.uppercased()).font(.subheadline.weight(.semibold)).frame(width: avatar, height: avatar).background(t.tile, in: Circle()).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.email).font(.body).lineLimit(typeSize.isAccessibilitySize ? nil : 1).truncationMode(.middle)
                        Text(p.sub).font(.subheadline).foregroundStyle(t.textSecondary)
                    }
                    Spacer(minLength: 0)
                }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60).accessibilityElement(children: .combine)
            }
        }
    }
}

/// PI-21n / 21p / 21t / 21v / 21w, PI-27..27h, PI-30: the people of a vault. Its owner takes them out here and sees the open invites.
struct VaultSharingBody: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    let vaultId: String
    let vaultName: String
    let itemCount: Int
    let onInviteAgain: () -> Void
    @State private var approving: InviteRow?
    @State private var cancelling: InviteRow?
    @State private var removing: VaultMember?
    /// What the last removal did; above the news about an invite.
    @State private var line: InviteNotice?
    /// The person whose items are taken back once more.
    @State private var retrying: String?

    private var people: [VaultMember] { shares.membersVault == vaultId ? shares.members : [] }
    private var left: [LeftPerson] { shares.leftBehind.filter { l in !people.contains { $0.userId == l.userId } } }
    /// The vault list says so too: this iPhone does not know its own address after a sign-in by another device.
    private var iOwn: Bool { ownVault || people.contains { owner($0) && isMe($0) } }
    private var ownVault: Bool { app.vaults.first { $0.id == vaultId }?.role == "owner" }
    private var accepted: [InviteRow] { shares.vaultInvites.filter { InviteMap.stage($0) == .accepted } }
    private var pending: [InviteRow] { shares.vaultInvites.filter { InviteMap.stage($0) == .invited } }
    private func owner(_ m: VaultMember) -> Bool { m.role == "owner" }
    private func isMe(_ m: VaultMember) -> Bool {
        m.userId == "me" || owner(m) && ownVault || !m.email.isEmpty && m.email.lowercased() == app.email.lowercased()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            if let n = line { InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id) }
            banner
            peopleHeader(t).padding(.leading, 16)
            if people.isEmpty, shares.membersFailed {
                InviteBanner(kind: .err, title: String(localized: "Couldn't load who has this vault"), text: String(localized: "Pass couldn't finish this. Check your connection, then try again."), id: "sharing-people-error")
                QuietButton(title: String(localized: "Try again"), id: "sharing-people-retry") { Task { await shares.refreshOwner(app: app, vault: vaultId) } }
            }
            if !people.isEmpty || !left.isEmpty || !rows.isEmpty || !shares.membersFailed { inviteCard(t) {
                if people.isEmpty, left.isEmpty, rows.isEmpty { LoadingLine(id: "sharing-people-loading") }
                ForEach(Array(people.enumerated()), id: \.element.id) { i, m in
                    memberRow(m)
                    if i < people.count - 1 || !left.isEmpty || !rows.isEmpty { Divider().overlay(t.separator).padding(.leading, 58) }
                }
                ForEach(Array(left.enumerated()), id: \.element.id) { i, l in
                    leftRow(l)
                    if i < left.count - 1 || !rows.isEmpty { Divider().overlay(t.separator).padding(.leading, 58) }
                }
                ForEach(Array(rows.enumerated()), id: \.element.id) { i, r in
                    row(r)
                    if i < rows.count - 1 { Divider().overlay(t.separator).padding(.leading, 58) }
                }
            }.accessibilityIdentifier("sharing-people") }
            actions
        }
        .bbColumn(680)
        .bbSheet(item: $approving) { r in
            ApproveInviteSheet(invite: r, vaultName: vaultName, itemCount: itemCount).environmentObject(app).environmentObject(shares).environment(\.theme, t).bbSheetSize()
        }
        .bbSheet(item: $cancelling) { r in
            CancelInviteSheet(invite: r, vaultName: vaultName).environmentObject(app).environmentObject(shares).environment(\.theme, t).bbSheetSize()
        }
        .bbSheet(item: $removing) { m in
            TakeBackSheet(target: TakeBackTarget(email: address(m), role: m.role, item: false)) {
                let who = address(m)
                say(await shares.removeMember(vaultId: vaultId, userId: m.userId, email: who ?? "", app: app), who: who)
            }.environmentObject(app).environment(\.theme, t)
            .bbSheetSize()
        }
        .onAppear {
            #if DEBUG
            if InviteDebug.ownerStage == "cancel" { cancelling = shares.vaultInvites.first }
            else if let st = InviteDebug.ownerStage, ["compare", "match", "mismatch", "verified", "fail"].contains(st) { approving = shares.vaultInvites.first }
            #endif
        }
    }

    private var rows: [InviteRow] { shares.vaultInvites + shares.gone }

    /// The address from the list, else from this iPhone's pins.
    private func address(_ m: VaultMember) -> String? {
        if !m.email.isEmpty { return m.email }
        return shares.pinList.first { $0.userId == m.userId && !$0.email.isEmpty }?.email
    }

    /// Only the owner gets "Remove", and never on their own row.
    private func memberRow(_ m: VaultMember) -> some View {
        let who = address(m), title = who ?? unknownPerson, initial = String(title.prefix(1))
        if iOwn, !owner(m), !isMe(m) {
            return PersonLine(initial: initial, title: title, sub: memberSub(m), role: roleWord(m.role),
                              action: PersonAction(title: String(localized: "Remove"), label: String(localized: "Remove \(who ?? thisPerson)", comment: "VoiceOver: take this person out of the vault; the value is an email address"),
                                                   id: "sharing-remove-\(who ?? m.userId)") { if retrying == nil { line = nil; removing = m } })
        }
        let pill = owner(m) ? InvitePill(text: isMe(m) ? String(localized: "Owner, you", comment: "Role pill: this account owns the vault") : String(localized: "Owner", comment: "Role pill: owns the vault"))
            : InvitePill(text: roleWord(m.role), ok: true)
        return PersonLine(initial: initial, title: title, sub: owner(m) ? nil : isMe(m) ? String(localized: "You", comment: "Under your own address in the list of people") : memberSub(m), pill: pill)
    }

    /// PI-27h: out of the vault, but items shared one by one are still with them.
    private func leftRow(_ l: LeftPerson) -> some View {
        let who = l.email.isEmpty ? nil : l.email, title = who ?? unknownPerson
        return PersonLine(initial: String(title.prefix(1)), title: title,
                          role: l.count.map { bbPlural("Still has ^[\($0) item](inflect: true)") } ?? String(localized: "Items not checked", comment: "A removed person: what they still have could not be read"),
                          action: PersonAction(title: String(localized: "Try again"), label: String(localized: "Try again to remove \(who ?? thisPerson)", comment: "VoiceOver; the value is an email address"),
                                               id: "sharing-retry-\(who ?? l.userId)", busy: retrying == l.userId) {
            guard retrying == nil else { return }
            line = nil; retrying = l.userId
            Task {
                let out = await shares.revokeLeft(vaultId: vaultId, userId: l.userId, email: l.email, app: app)
                retrying = nil
                say(out, who: who)
            }
        })
    }

    private func say(_ out: ShareModel.RemoveOutcome, who: String?) {
        let start = who ?? String(localized: "This person", comment: "Stands in for an email address that is not known, at the start of a sentence")
        let n: InviteNotice
        switch out {
        case .done:
            n = InviteNotice(kind: .ok, title: String(localized: "\(start) was removed", comment: "The value is an email address"), text: "", id: "sharing-line")
        case .failed(let why):
            n = InviteNotice(kind: .err, title: String(localized: "Couldn't remove \(who ?? thisPerson)", comment: "The value is an email address"), text: why, id: "sharing-line")
        case .half(let count, let plan):
            var words = count.map { bbPlural(LocalizedStringResource("\(start) no longer has the vault, but still has ^[\($0) item](inflect: true) you shared one by one. Try again.", comment: "The first value is an email address")) }
                ?? String(localized: "\(start) no longer has the vault, but Pass couldn't check the items you shared one by one. Try again.", comment: "The value is an email address")
            if plan { words += " " + String(localized: "Taking this back needs a Beebeeb plan right now.") }
            n = InviteNotice(kind: .err, title: "", text: words, id: "sharing-line")
        }
        line = n
        announce(n)
    }

    private func memberSub(_ m: VaultMember) -> String? {
        if let p = shares.pinList.first(where: { $0.userId == m.userId && $0.compared }), let d = p.date { return String(localized: "Key compared \(CompareCodec.day(d))", comment: "The value is a date such as 3 Mar 2026") }
        return nil
    }

    private func row(_ r: InviteRow) -> some View {
        let label = shares.ownerLabel(r)
        let st = InviteMap.stage(r)
        let pill: InvitePill = {
            switch st {
            case .invited: return InvitePill(text: pendingWord)
            case .accepted: return InvitePill(text: String(localized: "To approve", comment: "Invite: accepted, waiting for the owner to approve"), warn: true)
            case .ready: return InvitePill(text: String(localized: "Approved", comment: "Invitation: the owner approved"), ok: true)
            case .expired: return InvitePill(text: String(localized: "Expired", comment: "Invitation: no longer valid"))
            case .declined: return InvitePill(text: String(localized: "Declined", comment: "Invite: the person said no"))
            }
        }()
        let role = roleWord(r.role)
        return PersonLine(initial: String(label.prefix(1)), title: label, sub: st == .accepted ? String(localized: "Accepted · \(role)", comment: "Invite: accepted; the value is the role, such as Can edit") : role, pill: pill)
            .accessibilityElement(children: .combine).accessibilityIdentifier("sharing-invite-\(label)")
    }

    @ViewBuilder private var banner: some View {
        if let a = accepted.first {
            let who = shares.ownerPerson(a)
            InviteBanner(kind: .warn, title: String(localized: "\(who) accepted your invite", comment: "The value is an email address, or a stand-in when it is not known"),
                         text: String(localized: "Compare a safety number with them, then approve. Nothing in \(vaultName) is shared until you do."), id: "owner-notice")
        } else if let n = shares.ownerNotice {
            InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id)
        } else if let p = pending.first {
            let title = shares.ownerEmail(p).map { String(localized: "Waiting for \($0) to accept", comment: "The value is an email address") }
                ?? String(localized: "Waiting for them to accept", comment: "Invite: an open invite whose address is not known")
            InviteBanner(kind: .info, icon: "clock", title: title,
                         text: String(localized: "They see it in Shared with me. After they accept, you compare a safety number and approve. Nothing is shared until then."), id: "owner-notice")
        }
    }

    @ViewBuilder private var actions: some View {
        let open = accepted.count + pending.count
        let many = open > 1
        VStack(spacing: 8) {
            ForEach(Array(accepted.enumerated()), id: \.element.id) { i, a in
                let label = shares.ownerLabel(a)
                let known = shares.ownerEmail(a) != nil
                if app.mayWrite {
                    PrimaryButton(title: many && known ? String(localized: "Compare and approve \(label)", comment: "Invite: the value is an email address") : String(localized: "Compare and approve"),
                                  id: i == 0 ? "invite-compare-approve" : "invite-compare-approve-\(label)") { approving = a }
                }
                if InviteWired.cancel {
                    Button { cancelling = a } label: {
                        Text(many ? (known ? String(localized: "Take back the invite to \(label)", comment: "Invite: take back an invite sent to this address") : String(localized: "Take back the invite")) : String(localized: "Take back"))
                            .font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                    }.buttonStyle(.plain).hoverEffect(.highlight).foregroundStyle(t.textSecondary)
                        .accessibilityIdentifier(i == 0 ? "invite-cancel" : "invite-cancel-\(label)")
                }
            }
            ForEach(Array(pending.enumerated()), id: \.element.id) { i, p in
                let label = shares.ownerLabel(p)
                let known = shares.ownerEmail(p) != nil
                if InviteWired.cancel {
                    QuietButton(title: many ? (known ? String(localized: "Take back the invite to \(label)", comment: "Invite: take back an invite sent to this address") : String(localized: "Take back the invite")) : String(localized: "Take back"),
                                id: accepted.isEmpty && i == 0 ? "invite-cancel" : "invite-cancel-\(label)") { cancelling = p }
                }
            }
            if app.mayWrite, iOwn || !shares.gone.isEmpty {
                if !shares.gone.isEmpty {
                    QuietButton(title: String(localized: "Invite again"), id: "invite-again") { shares.gone = []; shares.ownerNotice = nil; onInviteAgain() }
                } else {
                    QuietButton(title: String(localized: "Invite someone"), id: "invite-again", action: onInviteAgain)
                }
            }
        }
    }
}

/// PI-21q..21u / 21x: compare the invitee's safety number, then approve.
struct ApproveInviteSheet: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.bbWidth) private var width
    let invite: InviteRow
    let vaultName: String
    let itemCount: Int
    @State private var info: CompareInfo?
    @State private var phase: ComparePhase = .ask
    @State private var verified: Date??   // .some(date?) when this device compared this person before
    @State private var working = false
    @State private var error: String?
    @State private var safetyFailed = false

    private var label: String { shares.ownerPerson(invite) }
    private var canApprove: Bool { info != nil && !working && (phase == .matched || verified != nil) }
    private var submitButton: some View {
        PrimaryButton(title: error == nil ? String(localized: "Approve", comment: "Approve invite: the button that shares the vault") : String(localized: "Try again"), busy: working, id: "approve-submit") { Task { await approve() } }
            .disabled(!canApprove).keyboardShortcut("s")
    }

    var body: some View {
        NavigationStack {
            Form {
                if let error {
                    Section {
                        InviteBanner(kind: .err, title: String(localized: "Couldn't approve", comment: "Approve invite: the approval failed"),
                                     text: ShareModel.isOffline(error) ? String(localized: "Pass couldn't reach Beebeeb. Nothing was shared. Try again when you're online.") : error, id: "approve-error")
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
                Section { VaultCard(name: vaultName, items: itemCount, role: invite.role, person: (String(label.prefix(1)), label, String(localized: "Accepted your invite"))) }
                    .listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                Section {
                    if let info {
                        if verified != nil, phase != .mismatch {
                            VerifiedCard(email: label, date: verified.flatMap { $0 })
                        } else {
                            CompareCard(info: info, email: label, phase: phase,
                                        onMatch: { phase = .matched }, onMismatch: { phase = .mismatch },
                                        onUndo: { phase = .ask }, onAgain: { phase = .ask }, vaultName: vaultName)
                        }
                    } else if safetyFailed {
                        InviteBanner(kind: .err, title: String(localized: "Couldn't load their safety number"),
                                     text: String(localized: "Pass couldn't reach Beebeeb. Nothing was shared. Try again when you're online."), id: "safety-error")
                        GlassButton(title: String(localized: "Try again"), id: "safety-retry") { Task { await load() } }
                    } else {
                        ProgressView().frame(maxWidth: .infinity).padding(.vertical, 30)
                            .accessibilityLabel(Text("Loading their safety number"))
                    }
                }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()).listRowSeparator(.hidden)
                Section {
                    Label("Approve re-encrypts \(vaultName) for them; Beebeeb can't read it.", systemImage: "info.circle")
                        .font(.footnote).foregroundStyle(t.textSecondary)
                        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()).listRowSeparator(.hidden)
                if width == .narrow {
                    Section { submitButton }.listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                }
            }
            .safeAreaInset(edge: .bottom) {
                if width != .narrow { submitButton.padding(.horizontal, 16).padding(.vertical, 8).background(t.bg) }
            }
            .navigationTitle("Approve invite").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).disabled(working).accessibilityIdentifier("approve-cancel") } }
        }
        .presentationDetents([.large])
        .interactiveDismissDisabled(working)
        .task { await load() }
    }

    private func load() async {
        safetyFailed = false
        info = await shares.inviteeSafety(invite, app: app)
        if info == nil { safetyFailed = true }
        let pin = shares.pinList.first { $0.userId == invite.inviteeId && $0.compared }
        if let pin { verified = .some(pin.date) }
        #if DEBUG
        switch InviteDebug.ownerStage {
        case "match", "fail": phase = .matched
        case "mismatch": phase = .mismatch
        case "verified": verified = .some(Date(timeIntervalSince1970: 1_763_900_000))
        default: break
        }
        if InviteDebug.ownerStage == "fail" { error = ShareModel.offlineMessage }
        #endif
    }

    private func approve() async {
        guard let info else { return }
        working = true; error = nil; defer { working = false }
        switch await shares.approve(invite, info: info, app: app) {
        case .done:
            shares.ownerNotice = InviteNotice(kind: .ok, title: String(localized: "\(label) can now open \(vaultName)", comment: "The first value is an email address, the second a vault's name"),
                                              text: String(localized: "Approved. The vault was re-encrypted for them; Beebeeb can't read it."), id: "owner-notice")
            await shares.refreshOwner(app: app, vault: invite.vaultId)
            dismiss()
        case .compare(let i):
            // Their key changed since it was pinned: compare the new number first.
            self.info = i; phase = .ask; verified = nil
        case .unknownRecipient: error = String(localized: "No Beebeeb account for this address.")
        case .failed(let m): error = m
        }
    }
}

/// PI-21o: confirm cancelling a sent invite.
struct CancelInviteSheet: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let invite: InviteRow
    let vaultName: String
    @State private var working = false
    @State private var error: String?
    private var label: String { shares.ownerLabel(invite) }

    var body: some View {
        ConfirmSheet(title: String(localized: "Take back invite", comment: "Sheet title: take back an invite"), cancel: String(localized: "Back"), cancelId: "cancel-invite-back", busy: working, dismiss: { dismiss() }) {
            SheetHeading(title: String(localized: "Take back the invite?"), sub: shares.ownerEmail(invite) != nil ? String(localized: "\(label) can't accept it any more. Nothing was shared, so nothing is removed.", comment: "The value is an email address") : String(localized: "This invite can't be accepted any more. Nothing was shared, so nothing is removed."), id: "cancel-invite-heading")
            if let error { InviteBanner(kind: .err, title: String(localized: "Couldn't take back the invite"), text: error, id: "cancel-invite-error") }
            peopleHeader(t).padding(.leading, 16).padding(.top, 8).padding(.bottom, -4)
            inviteCard(t) {
                ForEach(Array(shares.members.enumerated()), id: \.element.id) { i, m in
                    PersonLine(initial: String(m.email.prefix(1)), title: m.email, pill: InvitePill(text: m.role == "owner" ? String(localized: "Owner, you", comment: "Role pill: this account owns the vault") : roleWord(m.role)), compact: true, tint: personTint(i, dark: t.dark))
                        .accessibilityElement(children: .combine).accessibilityIdentifier("cancel-invite-person")
                    Divider().overlay(t.separator).padding(.leading, 58)
                }
                PersonLine(initial: String(label.prefix(1)), title: label, sub: roleWord(invite.role), pill: InvitePill(text: pendingWord), compact: true, tint: personTint(shares.members.count, dark: t.dark))
                    .accessibilityElement(children: .combine).accessibilityIdentifier("cancel-invite-person")
            }
        } bottom: {
            DestructiveButton(title: error == nil ? String(localized: "Take back") : String(localized: "Try again"), busy: working, id: "cancel-invite-confirm") { Task { await run() } }
        }
        .interactiveDismissDisabled(working)
    }

    private func run() async {
        working = true; error = nil; defer { working = false }
        switch await shares.cancelInvite(invite, app: app) {
        case .done: await shares.refreshOwner(app: app, vault: invite.vaultId); dismiss()
        case .failed(let m): error = m
        }
    }
}

/// PI-22x: confirm declining an invitation.
private struct DeclineSheet: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let invite: InviteRow
    @State private var working = false
    @State private var error: String?
    private var name: String { invite.vaultName ?? String(localized: "this vault", comment: "Stands in for a vault's name inside a sentence") }
    private var from: String { senderLabel(invite.inviterEmail) }

    var body: some View {
        ConfirmSheet(title: String(localized: "Decline invite", comment: "Sheet title: say no to an invitation"), cancel: String(localized: "Cancel"), cancelId: "decline-cancel", busy: working, dismiss: { dismiss() }) {
            SheetHeading(title: String(localized: "Decline \(name)?", comment: "The value is a vault's name"), sub: String(localized: "\(from) invited you to this vault.", comment: "The value is an email address"), id: "decline-heading")
            if let error { InviteBanner(kind: .err, title: String(localized: "Couldn't decline", comment: "Decline invite: the decline failed"), text: error, id: "decline-error") }
            infoCard(t, [("lock", String(localized: "Nothing is shared"), String(localized: "You don't get access to its items.")),
                         ("person.2", String(localized: "\(from) is told", comment: "The value is an email address"), String(localized: "Only they can invite you again."))])
        } bottom: {
            DestructiveButton(title: error == nil ? String(localized: "Decline invite") : String(localized: "Try again"), busy: working, id: "decline-confirm") { Task { await run() } }
        }
        .interactiveDismissDisabled(working)
    }

    private func run() async {
        working = true; error = nil; defer { working = false }
        switch await shares.decline(invite, app: app) {
        case .done: await shares.refreshInvites(app: app); dismiss()
        case .failed(let m): error = m
        }
    }
}

/// PI-22u: accepted, waiting for the owner. The number to read out; the vault opens here once they approve.
struct WaitingInviteView: View {
    @ScaledMetric private var tile: CGFloat = 44
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    let invite: InviteRow
    private var name: String { invite.vaultName ?? String(localized: "Shared vault", comment: "Stands in for the name of a shared vault") }
    private var from: String { senderLabel(invite.inviterEmail) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                // The accessibility sizes put the tile above the name so the name gets the full width.
                (typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10)) : AnyLayout(HStackLayout(spacing: 14))) {
                    Image(systemName: "person.2").font(.title).foregroundStyle(t.textSecondary).frame(width: tile, height: tile)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name).font(.title.bold()).fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
                        Text(verbatim: "\(from) · \(roleWord(invite.role))").font(.body).foregroundStyle(t.textSecondary)
                    }
                }.padding(.top, 8)
                InviteBanner(kind: .info, icon: "clock", title: String(localized: "Waiting for \(from) to approve", comment: "The value is an email address"),
                             text: String(localized: "You accepted. Nothing in \(name) is shared with you until they compare this safety number with you and approve."), id: "waiting-banner")
                if !invite.acceptedHere {
                    InviteBanner(kind: .info, icon: "iphone", title: String(localized: "Accepted on another device"),
                                 text: String(localized: "You accepted this invite on another device. Once \(from) approves, \(name) opens there. Open Pass on that device to finish."), id: "other-device-banner")
                } else {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Safety number").font(.footnote).foregroundStyle(t.textSecondary).accessibilityAddTraits(.isHeader)
                    if let d = shares.inviteNumbers[invite.id] {
                        FingerprintGroups(groups: d.split(separator: " ").map(String.init))
                    } else { ProgressView().accessibilityLabel(Text("Loading the safety number")) }
                    Text("When \(from) asks, read these out loud: in person, or on a call they started.").font(.subheadline).foregroundStyle(t.textSecondary)
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    .accessibilityElement(children: .contain).accessibilityIdentifier("waiting-number")
                }
                Text("\(name) opens on this \(BBDevice.word) once they approve. You can leave this screen.").font(.subheadline).foregroundStyle(t.textSecondary).padding(.horizontal, 4)
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .bbColumn(680)
        .background(t.bg).navigationTitle(Text(verbatim: "")).navigationBarTitleDisplayMode(.inline)
        .task {
            // Check again while this screen is open; the vault opens here as soon as the owner approves.
            while !Task.isCancelled {
                if InviteDebug.stageIsOff { await shares.refreshInvites(app: app) }
                if !shares.invites.contains(where: { $0.id == invite.id }) { dismiss(); return }
                try? await Task.sleep(nanoseconds: 4_000_000_000)
            }
        }
    }
}

#if !DEBUG
enum InviteDebug { static var stageIsOff: Bool { true } }
#else
extension InviteDebug { static var stageIsOff: Bool { stage == nil } }
#endif

#if DEBUG
extension InviteMap {
    /// The state mapping, run with SIMCTL_CHILD_BB_DEBUG_INVITE_CHECK=1; returns what is wrong (empty = all good).
    static func selfCheck() -> [String] {
        var bad: [String] = []
        func row(_ id: String, _ st: String, here: Bool = false, vault: String = "v", invitee: String = "") -> InviteRow {
            InviteRow(id: id, vaultId: vault, status: st, inviteeId: invitee, acceptedHere: here)
        }
        func eq<T: Equatable>(_ a: T, _ b: T, _ what: String) { if a != b { bad.append("\(what): \(a) != \(b)") } }
        eq(stage(row("1", "pending")), .invited, "pending")
        eq(stage(row("1", "accepted")), .accepted, "accepted")
        eq(stage(row("1", "ready")), .ready, "ready")
        eq(stage(row("1", "approved")), .ready, "approved reads ready")
        eq(stage(row("1", "expired")), .expired, "expired")
        eq(stage(row("1", "cancelled")), .declined, "cancelled")
        eq(recipientList([row("1", "pending"), row("2", "ready", here: true), row("3", "accepted", here: true)]).map(\.id), ["1", "3"], "ready rows leave the list")
        // The owner cancelled: a waiting invite is gone and its vault never arrived.
        eq(cancelled(before: ["1": row("1", "accepted", here: true, vault: "va")], now: [], vaultIds: []).map(\.id), ["1"], "cancelled is seen")
        eq(cancelled(before: ["1": row("1", "accepted", here: true, vault: "va")], now: [], vaultIds: ["va"]).map(\.id), [], "approved is not cancelled")
        eq(cancelled(before: ["1": row("1", "accepted", here: true)], now: [row("1", "accepted", here: true)], vaultIds: []).map(\.id), [], "still listed is not cancelled")
        // The owner's view: an open invite that vanished without the invitee joining was declined.
        eq(gone(before: ["1": row("1", "pending")], now: [], memberIds: []).map(\.id), ["1"], "declined is seen")
        eq(gone(before: ["1": row("1", "accepted", invitee: "u")], now: [], memberIds: ["u"]).map(\.id), [], "joined is not declined")
        // pia-109: approved -> finish; a failed finish stays listed and is not retried silently.
        let appr = row("a", "approved", here: true), other = row("b", "approved", here: false)
        eq(toFinish([appr, other, row("c", "accepted", here: true)]).map(\.id), ["a"], "approved here is finished")
        eq(toFinish([appr], skipping: ["a"]).map(\.id), [], "no silent retry")
        eq(recipientList([appr], finishFailed: ["a"]).map(\.id), ["a"], "failed finish stays listed")
        eq(recipientList([appr, other]).map(\.id), ["b"], "approved without an accept record here stays listed")
        eq(finishFailure("x invite_not_accepted y", sender: "n@k.io")?.title, "This invite wasn't accepted on this \(BBDevice.word)", "not accepted text")
        eq(finishFailure("bad format: peer_key_changed:{}", sender: "n@k.io")?.title, "n@k.io's key changed", "key changed text")
        eq(finishFailure("boom", sender: "n") == nil, true, "other errors fall through")
        eq(rowTitle(row("p", "pending"), sender: "n@k.io"), "Shared vault from n@k.io", "unnamed row title")
        // pia-109: the pin is saved after accept (only when dirty) and loaded on unlock.
        var disk: String?, dirty = true, marked = 0
        eq(PeerPersist.save(dirty: { dirty }, blob: { "BLOB" }, write: { disk = $0 }, saved: { dirty = false; marked += 1 }), true, "pin saved when dirty")
        eq(disk, "BLOB", "blob written"); eq(marked, 1, "marked saved after write")
        eq(PeerPersist.save(dirty: { dirty }, blob: { "X" }, write: { disk = $0 }, saved: { marked += 1 }), false, "clean store is not rewritten")
        var loaded: String?
        eq(PeerPersist.load(blob: disk, into: { loaded = $0 }), true, "pin loaded on unlock"); eq(loaded, "BLOB", "loaded the saved blob")
        eq(PeerPersist.load(blob: nil, into: { _ in loaded = "bad" }), false, "no blob, nothing loaded")
        eq(SharedGate.showRow(items: 0, vaults: 0), false, "no row without anything")
        SharedGate.invites = 1
        eq(SharedGate.showRow(items: 0, vaults: 0), true, "an invite makes the row reachable")
        SharedGate.invites = 0
        return bad
    }
}
#endif
