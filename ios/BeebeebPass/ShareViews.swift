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
    var sentTo: [String: String] = KeyStore().sentTo { didSet { if sentTo != oldValue { KeyStore().saveSentTo(sentTo) } } }    // invite id -> the address it was typed for (the server keeps none)
    var pendingEmail: String?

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

    /// True once the shared-vault list has been read at least once (the header share button waits for it).
    @Published var sharedLoaded = false

    func refresh(app: AppModel) async {
        let s = app.session, vid = app.selected?.id
        let r: (String?, String?, [SharedVaultRow], [String: Int]?) = await Task.detached {
            var rows: [SharedVaultRow] = [], counts: [String: Int] = [:]
            var sv: [SharedVaultRow]?
            if let j = try? s.sharedVaults(), let list = try? Decode.sharedVaults(j) {
                sv = list; rows = list
                for v in list {
                    if let pj = try? s.pullItems(vaultId: v.vaultId, since: 0), let live = try? Decode.items(pj, vault: v.vaultId) { counts[v.vaultId] = live.count }
                }
            }
            return (vid.flatMap { try? s.members(vaultId: $0) }, try? s.sharedItems(), rows, sv == nil ? nil : counts)
        }.value
        if let j = r.0, let m = try? Decode.members(j) { members = m }
        if let j = r.1, let list = try? Decode.shared(j) { shared = list }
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
        pendingEmail = email.trimmingCharacters(in: .whitespaces).lowercased()
        let out: ShareOutcome = await Task.detached {
            do { try s.invite(vaultId: vault, email: email, roleName: role); return .done }
            catch {
                let m = AppModel.message(error)
                return CompareCodec.outcome(for: m, pin: nil) ?? .failed(m)
            }
        }.value
        app.savePeersIfDirty()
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
                let m = AppModel.message(error)
                return CompareCodec.outcome(for: m, pin: pin) ?? .failed(m)
            }
        }.value
        app.savePeersIfDirty()
        if case .done = out, !(sharedOut[item] ?? []).contains(where: { $0.caseInsensitiveCompare(email) == .orderedSame }) { sharedOut[item, default: []].append(email) }
        return out
    }
}

private func initials(_ email: String) -> String { String(email.prefix(1)).uppercased() }

/// Small overlapping avatars for a row: the other members of the vault plus anyone this item was shared to.
struct SharedAvatars: View {
    @Environment(\.theme) private var t
    let emails: [String]
    var body: some View {
        if !emails.isEmpty {
            HStack(spacing: -6) {
                ForEach(Array(emails.prefix(3).enumerated()), id: \.offset) { _, e in
                    Text(initials(e)).font(.system(size: 10, weight: .bold)).frame(width: 20, height: 20)
                        .background(t.accent, in: Circle()).foregroundStyle(t.accentTextOn)
                        .overlay(Circle().stroke(t.card, lineWidth: 1.5))
                }
            }.accessibilityIdentifier("shared-avatars").accessibilityLabel("Shared with \(emails.count)")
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
    @State private var done: String?
    @State private var compare: CompareInfo?
    @State private var phase: ComparePhase = .ask
    @State private var unknown = false
    @State private var pins: [PeerPin] = []
    @State private var sharing = false   // whole vault: the Sharing view (invites) instead of the form

    private var valid: Bool { email.contains("@") && email.contains(".") }
    private var typed: String { email.trimmingCharacters(in: .whitespaces).lowercased() }
    private var verifiedPin: PeerPin? { pins.first { $0.compared && $0.email == typed } }
    /// Share stays off while a compare is open and not confirmed.
    private var canShare: Bool { valid && !working && (wholeVault || compare == nil || phase == .matched) }
    private var vaultName: String { app.selected?.name ?? "the vault" }

    var body: some View {
        if app.localUnlocked { NavigationStack { NeedsSyncCard(area: "Share") } } else { accountBody }
    }

    private var accountBody: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    if wholeVault && sharing {
                        VaultSharingBody(vaultId: row.vaultId, vaultName: vaultName, itemCount: app.items.count,
                                         onInviteAgain: { sharing = false; email = "" })
                    } else if let done {
                        VStack(spacing: 10) {
                            Image(systemName: "checkmark.circle.fill").font(.system(size: 40)).foregroundStyle(t.green)
                            Text("Shared with \(done)").font(.system(size: 20, weight: .semibold)).multilineTextAlignment(.center)
                            Text(wholeVault ? "They get an invite to \(vaultName). Once they accept, you confirm their key and they see the whole vault."
                                     : "\(row.item.title) is re-encrypted for them. They see it under Shared with me.")
                                .font(.system(size: 15)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        }.frame(maxWidth: .infinity).padding(.top, 40).accessibilityIdentifier("share-done")
                    } else {
                        Picker("Scope", selection: $wholeVault) {
                            Text("This item").tag(false); Text("Whole vault").tag(true)
                        }.pickerStyle(.segmented).accessibilityIdentifier("share-scope")
                        .padding(.top, -14).padding(.bottom, 4)  // PI-21f: 12pt under the title bar, 23pt to the address label
                        .onChange(of: wholeVault) { _, v in
                            compare = nil; phase = .ask; unknown = false; error = nil
                            if v { Task { await openSharing() } }
                        }
                        if wholeVault { VaultCard(name: vaultName, items: app.items.count) }
                        BBField(label: "Beebeeb address", icon: "envelope", text: $email, id: "share-email") {
                            if compare?.changed == true { StatusPill(text: "Key changed", icon: "shield", kind: .red, id: "share-pill-changed") }
                            else if compare != nil { StatusPill(text: "Found", icon: "checkmark", id: "share-pill-found") }
                            else if verifiedPin != nil { StatusPill(text: "Verified", icon: "shield", id: "share-pill-verified") }
                        }
                        .overlay(alignment: .bottom) {
                            if unknown { RoundedRectangle(cornerRadius: Radius.xl).stroke(t.redText, lineWidth: 1.5).frame(height: 46).allowsHitTesting(false) }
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
                        HStack {
                            Text("Permission").font(.system(size: 17))
                            Spacer()
                            Picker("Permission", selection: $canEdit) {
                                Text("Can view").tag(false); Text("Can edit").tag(true)
                            }.pickerStyle(.segmented).frame(width: 190).accessibilityIdentifier("share-permission")
                        }.padding(.top, 6)
                        if !unknown { Label(wholeVault ? "They accept in Shared with me. Then you compare a safety number with them and approve. Nothing in \(vaultName) is shared until you do."
                              : "The recipient needs a Beebeeb account. They get \(row.item.title) re-encrypted for them; Beebeeb can't read it.",
                              systemImage: "info.circle")
                            .font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(12)
                            .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)) }
                        if let error {
                            Text(error).font(.system(size: 13)).foregroundStyle(t.redText).accessibilityIdentifier("share-error")
                        }
                        if !unknown { Button { Task { await send() } } label: {
                            Text(working ? "Sharing." : (wholeVault ? "Send invite" : "Share")).font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 50)
                                .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl)).foregroundStyle(t.accentTextOn)
                        }.disabled(!canShare).opacity(canShare ? 1 : 0.5).accessibilityIdentifier("share-submit") }
                    }
                }.padding(16)
            }
            .background(t.surface)
            .task {
                pins = await shares.pins(app: app)
                if startWhole { await openSharing() }
                #if DEBUG
                if InviteDebug.ownerStage != nil { wholeVault = true; await openSharing(); sharing = InviteDebug.ownerStage != "send" }
                #endif
            }
            .navigationTitle(wholeVault ? (sharing ? "Sharing" : "Share \(vaultName)") : "Share \(row.item.title)").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button(done == nil && !(wholeVault && sharing) ? "Cancel" : (wholeVault && sharing ? "Done" : "Close")) { dismiss() }.accessibilityIdentifier("share-cancel") }
            }
        }
        .presentationDetents([.large])
    }

    /// Whole vault: open invites (or news about one) show the Sharing view; none shows the form.
    private func openSharing() async {
        await shares.refreshOwner(app: app, vault: row.vaultId)
        sharing = !shares.vaultInvites.isEmpty || !shares.gone.isEmpty || shares.ownerNotice != nil
    }

    private func send() async {
        working = true; error = nil; defer { working = false }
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
            else { done = e }
        case .compare(let info): compare = info; phase = .ask; pins = await shares.pins(app: app)
        case .unknownRecipient: unknown = true
        case .failed(let m): error = m
        }
    }
}

/// "3 Mar 2026"; nil for no date (0).
private func sinceDate(_ unix: Int64) -> String? {
    guard unix > 0 else { return nil }
    let f = DateFormatter()
    f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "d MMM yyyy"
    return "since " + f.string(from: Date(timeIntervalSince1970: TimeInterval(unix)))
}

/// The sender is always an address, never a name.
private func senderLabel(_ email: String) -> String { email.contains("@") ? email : "Another Beebeeb account" }

private func itemsWord(_ n: Int) -> String { "\(n) item\(n == 1 ? "" : "s")" }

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
            Image(systemName: ok ? "checkmark" : "exclamationmark.circle").font(.system(size: 15, weight: .semibold)).foregroundStyle(c).padding(.top, 2)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 15, weight: .semibold)).foregroundStyle(t.text)
                Text(text).font(.system(size: 15)).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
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
        if isVault {
            let n = count
            return [("lock", "You lose access", n.map { "You can't open its \(itemsWord($0)) anywhere." } ?? "You can't open its items anywhere."),
                    ("person.2", "\(from) keeps it", "Items you added stay with them."),
                    ("trash", "Removed from this iPhone", n.map { "The \(itemsWord($0)) cached here \($0 == 1 ? "is" : "are") deleted." } ?? "The items cached here are deleted.")]
        }
        return [("lock", "You lose access", "You can't open it on any device."),
                ("person.2", "\(from) keeps it", "Only they can share it with you again."),
                ("trash", "Removed from this iPhone", "The copy cached here is deleted now.")]
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Leave \(name)?").font(.system(size: 28, weight: .bold)).accessibilityIdentifier("leave-sheet-heading")
                        Text("\(from) shared this \(isVault ? "vault" : "item") with you.").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    }
                    if let error {
                        NoticeBanner(ok: false, title: "Couldn't leave \(name)",
                                     text: error.hasPrefix("You're offline")
                                        ? "Pass couldn't reach Beebeeb. Nothing changed: you still have access and nothing was removed. Try again when you're online."
                                        : error,
                                     id: "leave-sheet-error")
                    }
                    VStack(spacing: 0) {
                        ForEach(Array(rows.enumerated()), id: \.offset) { i, r in
                            HStack(spacing: 14) {
                                Image(systemName: r.0).font(.system(size: 17)).foregroundStyle(t.textSecondary).frame(width: 28)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(r.1).font(.system(size: 17))
                                    Text(r.2).font(.system(size: 15)).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                                }
                                Spacer(minLength: 0)
                            }.padding(.horizontal, 14).padding(.vertical, 10).accessibilityElement(children: .combine).accessibilityIdentifier("leave-sheet-row-\(i)")
                            if i < rows.count - 1 { Divider().overlay(t.separator).padding(.leading, 56) }
                        }
                    }
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    Button { Task { await leave() } } label: {
                        ZStack {
                            if working { ProgressView().tint(.white) }
                            else { Text(error == nil ? "Leave \(name)" : "Try again").font(.system(size: 17, weight: .semibold)) }
                        }
                        .frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(.white)
                        .background(t.red, in: RoundedRectangle(cornerRadius: Radius.xl))
                    }.disabled(working).accessibilityIdentifier("leave-sheet-confirm")
                }.padding(16)
            }
            .background(t.surface)
            .navigationTitle(isVault ? "Leave vault" : "Leave item").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Cancel") { dismiss() }.foregroundStyle(t.textSecondary).accessibilityIdentifier("leave-sheet-cancel") } }
        }
        .presentationDetents([.height(error == nil ? 470 : 580)])
        .interactiveDismissDisabled(working)
    }

    private func leave() async {
        working = true; defer { working = false }
        switch await run() {
        case .done:
            if isVault {
                onDone("You left \(name)", "\(count.map { "Its \(itemsWord($0)) \($0 == 1 ? "was" : "were") removed" } ?? "Its items were removed") from this iPhone. \(from) still has it and can share it with you again.")
            } else {
                onDone("You left \(name)", "It was removed from this iPhone. \(from) still has it and can share it with you again.")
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
        if invites > 0 { parts.append("\(invites) invitation\(invites == 1 ? "" : "s")") }
        if vaults > 0 { parts.append("\(vaults) vault\(vaults == 1 ? "" : "s")") }
        if items > 0 || (vaults == 0 && invites == 0) { parts.append("\(items) item\(items == 1 ? "" : "s")") }
        return parts.joined(separator: " · ")
    }
    /// A read failed with core's "unknown vault": the selected vault was left. AppModel.message maps it to this text.
    static func isLeftVault(_ error: String?) -> Bool { error == vaultGone }
    /// AppModel.message's text for core's "unknown vault". It is shown as "You left this vault" (PI-22r) only for a shared vault.
    static let vaultGone = "That vault isn't available on this iPhone."
}

/// PI-22r: what a vault shows after you left it and open it again.
struct LeftVaultView: View {
    @Environment(\.theme) private var t
    var from: String = ""
    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: "person.2").font(.system(size: 26)).foregroundStyle(t.textSecondary).frame(width: 52, height: 52)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
            Text("You left this vault.").font(.system(size: 22, weight: .bold)).accessibilityIdentifier("left-vault-title")
            Text("Its items were removed from this iPhone. \(senderLabel(from)) still has it and can share it with you again.")
                .font(.system(size: 17)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
        }
        .padding(.horizontal, 28).frame(maxWidth: .infinity, maxHeight: .infinity).background(t.surface)
    }
}

/// Swipe left on a row to leave: reveals a red label and opens the leave sheet past 70 pt.
private struct SwipeToLeave: ViewModifier {
    @Environment(\.theme) private var t
    let action: () -> Void
    @State private var dx: CGFloat = 0
    func body(content: Content) -> some View {
        ZStack(alignment: .trailing) {
            Text("Leave").font(.system(size: 15, weight: .semibold)).foregroundStyle(.white)
                .frame(width: max(0, -dx), alignment: .center).frame(maxHeight: .infinity).background(t.red).clipped().opacity(dx < -4 ? 1 : 0)
            content.background(t.card).offset(x: dx)
        }
        .simultaneousGesture(DragGesture(minimumDistance: 16)
            .onChanged { g in
                if abs(g.translation.width) > abs(g.translation.height) { dx = min(0, max(-110, g.translation.width)) }
            }
            .onEnded { g in
                let hit = g.translation.width < -70 && abs(g.translation.width) > abs(g.translation.height)
                withAnimation(.easeOut(duration: 0.15)) { dx = 0 }
                if hit { action() }
            })
    }
}

/// PI-22: vaults and items other people shared with this account, with Leave.
struct SharedWithMeView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var opened: [String: PassItem] = [:]
    @State private var leaving: LeaveTarget?
    @State private var done: (title: String, text: String)?
    @State private var declining: InviteRow?
    @State private var busyInvite: String?

    private let footnote = "Leaving a shared vault removes it from your devices. It stays with the people who still share it."

    private func header(_ s: String, _ id: String) -> some View {
        Text(s).font(.system(size: 13)).tracking(0.4).foregroundStyle(t.textTertiary).padding(.leading, 16).accessibilityIdentifier(id)
    }

    private func card<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        VStack(spacing: 0, content: c)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .clipShape(RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
    }

    private func pill(_ role: String) -> some View {
        Text(role == "viewer" ? "Can view" : "Can edit").font(.system(size: 12, weight: .medium))
            .foregroundStyle(t.textSecondary).padding(.horizontal, 8).padding(.vertical, 3)
            .background(t.badge, in: Capsule()).accessibilityIdentifier("shared-role")
    }

    private func chevron() -> some View {
        Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary)
    }

    private func vaultRow(_ v: SharedVaultRow) -> some View {
        let sub = ([senderLabel(v.fromEmail), sinceDate(v.joinedAt)] + [shares.vaultCounts[v.vaultId].map(itemsWord)]).compactMap { $0 }.joined(separator: " · ")
        return HStack(spacing: 12) {
            Image(systemName: "person.2").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                .frame(width: 32, height: 32).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            VStack(alignment: .leading, spacing: 2) {
                Text(v.name).font(.system(size: 17)).accessibilityIdentifier("shared-vault-name")
                Text(sub).font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(5).truncationMode(.tail)
                    .accessibilityIdentifier("shared-vault-sub")
            }
            Spacer(minLength: 8)
            pill(v.role)
            chevron()
        }
        .padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60)
        .accessibilityElement(children: .contain).accessibilityIdentifier("shared-vault-row-\(v.name)")
    }

    private func leaveVaultRow(_ v: SharedVaultRow) -> some View {
        Button { leaving = .vault(v, count: shares.vaultCounts[v.vaultId]) } label: {
            HStack(spacing: 12) {
                Image(systemName: "minus.circle").font(.system(size: 17)).frame(width: 32)
                Text("Leave \(v.name)").font(.system(size: 17))
                Spacer()
            }.foregroundStyle(t.red).padding(.horizontal, 14).padding(.vertical, 12)
        }.buttonStyle(.plain).accessibilityIdentifier("shared-leave-vault-\(v.name)")
    }

    private func itemRow(_ s: SharedItemRow) -> some View {
        let item = opened[s.id]
        let sub = [senderLabel(s.fromEmail), sinceDate(s.createdAt)].compactMap { $0 }.joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 12) {
                Text(String((item?.title ?? s.fromEmail).prefix(1)).uppercased()).font(.system(size: 15, weight: .semibold))
                    .frame(width: 32, height: 32).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                VStack(alignment: .leading, spacing: 2) {
                    Text(item?.title ?? "Shared item").font(.system(size: 17)).accessibilityIdentifier("shared-title")
                    Text(sub).font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(5).truncationMode(.tail)
                        .accessibilityIdentifier("shared-item-sub")
                }
                Spacer(minLength: 8)
                pill(s.role)
                chevron()
            }
            if let item {
                ForEach(item.fields.filter { $0.kind != "hidden" && $0.kind != "pin" && !$0.value.isEmpty }) { f in
                    Text("\(f.name): \(f.value)").font(.bbMono).foregroundStyle(t.textSecondary).padding(.leading, 44)
                }
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60).frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain).accessibilityIdentifier("shared-row-\(s.fromEmail)")
    }

    private func inviteRow(_ r: InviteRow) -> some View {
        let st = InviteMap.stage(r)
        let sub = InviteMap.rowSub(r, sender: senderLabel(r.inviterEmail))
        let head = HStack(spacing: 12) {
            Image(systemName: "person.2").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                .frame(width: 32, height: 32).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            VStack(alignment: .leading, spacing: 2) {
                Text(InviteMap.rowTitle(r, sender: senderLabel(r.inviterEmail))).font(.system(size: 17)).accessibilityIdentifier("invite-name")
                Text(sub).font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(2).accessibilityIdentifier("invite-sub")
            }
            Spacer(minLength: 8)
            if st == .accepted { InvitePill(text: "Waiting", warn: true) }
            else if st == .expired { InvitePill(text: "Expired") }
            else { pill(r.role) }
            if st == .accepted { chevron() }
        }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60)
        return VStack(spacing: 0) {
            if st == .accepted {
                NavigationLink { WaitingInviteView(invite: r).environmentObject(shares).environmentObject(app) } label: { head }
                    .buttonStyle(.plain).accessibilityIdentifier("invite-waiting-\(r.vaultName ?? r.id)")
            } else { head }
            if st == .invited {
                Divider().overlay(t.separator).padding(.leading, 58)
                HStack(spacing: 12) {
                    if InviteWired.decline {
                    Button { declining = r } label: {
                        Text("Decline").font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 34).foregroundStyle(t.text)
                            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.lg))
                            .overlay(RoundedRectangle(cornerRadius: Radius.lg).stroke(t.separatorStrong, lineWidth: 0.5))
                    }.buttonStyle(.plain).accessibilityIdentifier("invite-decline-\(r.vaultName ?? r.id)")
                    }
                    Button { Task { busyInvite = r.id; await shares.accept(r, app: app); busyInvite = nil } } label: {
                        ZStack {
                            if busyInvite == r.id { ProgressView().tint(t.accentTextOn) }
                            else { Text(shares.acceptFailed.contains(r.id) ? "Try again" : "Accept").font(.system(size: 17, weight: .semibold)) }
                        }.frame(maxWidth: .infinity).frame(height: 34).foregroundStyle(t.accentTextOn)
                            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.lg))
                    }.buttonStyle(.plain).disabled(busyInvite != nil).accessibilityIdentifier("invite-accept-\(r.vaultName ?? r.id)")
                }.padding(.horizontal, 14).padding(.vertical, 10)
            } else if st == .expired {
                Text("This invite expired. Ask \(senderLabel(r.inviterEmail)) to invite you again.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 14).padding(.bottom, 10).accessibilityIdentifier("invite-expired")
            }
        }
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
        .accessibilityElement(children: .contain).accessibilityIdentifier("invite-row-\(r.vaultName ?? r.id)")
    }

    private func itemTarget(_ s: SharedItemRow) -> LeaveTarget { .item(s, title: opened[s.id]?.title ?? "Shared item") }

    var body: some View {
        let vaults = shares.sharedVaults
        let several = vaults.count > 1
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                if let done {
                    NoticeBanner(ok: true, title: done.title, text: done.text, id: "shared-banner")
                }
                if let n = shares.inviteNotice { InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id) }
                if !shares.invites.isEmpty {
                    header("INVITATIONS", "shared-section-invites")
                    ForEach(shares.invites) { inviteRow($0) }
                    if shares.invites.contains(where: { InviteMap.stage($0) == .invited }) {
                        Text("Accepting doesn't open the vault yet. The owner compares a safety number with you first, then approves.")
                            .font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(.horizontal, 4).accessibilityIdentifier("invite-footnote")
                    }
                }
                if shares.shared.isEmpty && vaults.isEmpty && shares.invites.isEmpty {
                    Text("Nothing shared with you yet.").foregroundStyle(t.textTertiary).frame(maxWidth: .infinity).padding(.top, 60)
                        .accessibilityIdentifier("shared-empty")
                }
                if !vaults.isEmpty {
                    header("VAULTS", "shared-section-vaults")
                    if several {
                        ForEach(vaults) { v in
                            card { vaultRow(v); Divider().overlay(t.separator).padding(.leading, 58); leaveVaultRow(v) }
                        }
                        Text(footnote).font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(.horizontal, 4).accessibilityIdentifier("shared-footnote")
                    } else {
                        card { vaultRow(vaults[0]) }
                    }
                }
                if !shares.shared.isEmpty {
                    header("ITEMS", "shared-section-items")
                    card {
                        ForEach(Array(shares.shared.enumerated()), id: \.element.id) { i, s in
                            itemRow(s)
                                .modifier(SwipeToLeave { leaving = itemTarget(s) })
                                .contextMenu { Button(role: .destructive) { leaving = itemTarget(s) } label: { Label("Leave", systemImage: "minus.circle") } }
                                .accessibilityAction(named: "Leave") { leaving = itemTarget(s) }
                            if i < shares.shared.count - 1 { Divider().overlay(t.separator).padding(.leading, 58) }
                        }
                    }
                }
                if vaults.count == 1 {
                    Text(footnote).font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(.horizontal, 4).accessibilityIdentifier("shared-footnote")
                    Button { leaving = .vault(vaults[0], count: shares.vaultCounts[vaults[0].vaultId]) } label: {
                        Text("Leave \(vaults[0].name)").font(.system(size: 17, weight: .semibold)).foregroundStyle(t.red)
                            .frame(maxWidth: .infinity).frame(height: 44)
                    }.buttonStyle(.plain).accessibilityIdentifier("shared-leave-vault-\(vaults[0].name)")
                }
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .background(t.surface).navigationTitle("Shared with me").navigationBarTitleDisplayMode(.large)
        .sheet(item: $declining) { r in DeclineSheet(invite: r).environmentObject(app).environmentObject(shares).environment(\.theme, t) }
        .refreshable { shares.finishFailed = [:]; shares.inviteNotice = nil; await app.loadVaults(); await shares.refresh(app: app) }
        .sheet(item: $leaving) { target in
            LeaveSheet(target: target, run: {
                switch target {
                case .item(let r, _): return await shares.leaveItem(r, app: app)
                case .vault(let v, _): return await shares.leaveVault(v, app: app)
                }
            }, onDone: { title, text in done = (title, text) })
            .environment(\.theme, t)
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
            for s in shares.shared where opened[s.id] == nil {
                if let it = await shares.openTitle(s, app: app) { opened[s.id] = it }
            }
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
    static func isOffline(_ m: String) -> Bool { m.hasPrefix("You're offline") }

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
            if st == "approved" { inviteNotice = InviteNotice(kind: .ok, title: "Design reviews is shared with you", text: "noor@kestrel.io approved. Its 23 items are on this iPhone now.", id: "invite-notice") }
            if st == "cancelled" { inviteNotice = InviteNotice(kind: .info, title: "noor@kestrel.io cancelled the invite", text: "Nothing was shared. Design reviews is no longer in your invitations; only they can invite you again.", id: "invite-notice") }
            return
        }
        #endif
        let j: String? = await Task.detached { try? s.invites() }.value
        guard let j, let rows = try? Decode.invites(j) else { return }
        var finished: InviteRow?
        for r in InviteMap.toFinish(rows, skipping: Set(finishFailed.keys)) {
            let fail: (shown: String, raw: String)? = await Task.detached { do { try s.finishInvite(inviteId: r.id); return nil } catch { return (AppModel.message(error), AppModel.message(error) + " \(error)") } }.value
            if let fail {
                let err = fail.shown
                if let m = InviteMap.finishFailure(fail.raw, sender: senderLabel(r.inviterEmail)) {
                    finishFailed[r.id] = m.text
                    inviteNotice = InviteNotice(kind: .warn, title: m.title, text: m.text, id: "invite-notice")
                } else if Self.isOffline(err) {
                    inviteNotice = InviteNotice(kind: .err, title: "Couldn't open the shared vault", text: Self.acceptOffline, id: "invite-notice")
                } else {
                    finishFailed[r.id] = err
                    inviteNotice = InviteNotice(kind: .err, title: "Couldn't open the shared vault", text: err, id: "invite-notice")
                }
            } else { finished = r; waitingSeen[r.id] = nil; finishFailed[r.id] = nil }
        }
        app.savePeersIfDirty()
        if let f = finished {
            await app.loadVaults()
            await refresh(app: app)
            let name = f.vaultName ?? sharedVaults.first { $0.vaultId == f.vaultId }?.name ?? "The vault"
            let n = vaultCounts[f.vaultId].map { "Its \(itemsWord($0)) \($0 == 1 ? "is" : "are") on this iPhone now." } ?? "It is on this iPhone now."
            inviteNotice = InviteNotice(kind: .ok, title: "\(name) is shared with you", text: "\(senderLabel(f.inviterEmail)) approved. \(n)", id: "invite-notice")
        }
        let vaultIds = Set(sharedVaults.map(\.vaultId))
        let cancelled = InviteMap.cancelled(before: waitingSeen, now: rows, vaultIds: vaultIds)
        if let c = cancelled.first {
            let who = senderLabel(c.inviterEmail), name = c.vaultName ?? "The vault"
            inviteNotice = InviteNotice(kind: .info, title: "\(who) cancelled the invite", text: "Nothing was shared. \(name) is no longer in your invitations; only they can invite you again.", id: "invite-notice")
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

    static let acceptOffline = "Pass couldn't reach Beebeeb. Nothing changed: the invite is still here. Try again when you're online."

    func accept(_ r: InviteRow, app: AppModel) async {
        let s = app.session, id = r.id
        let err: String? = await Task.detached { do { try s.acceptInvite(id: id); return nil } catch { return AppModel.message(error) } }.value
        let name = r.vaultName ?? "this vault"
        if let err {
            acceptFailed.insert(id)
            inviteNotice = InviteNotice(kind: .err, title: "Couldn't accept \(name)", text: Self.isOffline(err) ? Self.acceptOffline : err, id: "invite-notice")
            return
        }
        acceptFailed.remove(id); inviteNotice = nil
        app.savePeersIfDirty()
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
        app.savePeersIfDirty()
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
        guard had else { return false }
        vaultInvites = []; ownerSeen = [:]; gone = []; ownerNotice = nil
        return true
    }

    func refreshOwner(app: AppModel, vault: String) async {
        let s = app.session
        scopeOwner(to: vault)
        #if DEBUG
        if let st = InviteDebug.ownerStage { stageOwner(st, vault: vault, app: app); return }
        #endif
        let r: (String?, String?, String?) = await Task.detached { (try? s.vaultInvites(vaultId: vault), try? s.members(vaultId: vault), try? s.peersList()) }.value
        app.savePeersIfDirty()
        if let j = r.1, let m = try? Decode.members(j) { members = m }
        pinList = CompareCodec.pins(r.2)
        guard let j = r.0, let rows = try? Decode.invites(j) else { return }
        let known = Set(vaultInvites.map(\.id))
        if let e = pendingEmail, let fresh = rows.first(where: { !known.contains($0.id) }) { sentTo[fresh.id] = e; pendingEmail = nil }
        let g = InviteMap.gone(before: ownerSeen, now: rows, memberIds: Set(members.map(\.userId)))
        for x in g where !gone.contains(where: { $0.id == x.id }) { gone.append(x); ownerSeen[x.id] = nil }
        for x in rows { ownerSeen[x.id] = x }
        vaultInvites = rows
        if let x = g.first {
            let label = ownerLabel(x)
            ownerNotice = InviteNotice(kind: .info, title: "\(label) declined your invite", text: "Nothing was shared. You can invite them again.", id: "owner-notice")
        }
    }

    /// The address an invite was typed for: this session's record, else a pin by the invitee's id.
    func ownerLabel(_ r: InviteRow) -> String {
        if let e = sentTo[r.id], !e.isEmpty { return e }
        if !r.inviteeId.isEmpty, let p = pinList.first(where: { $0.userId == r.inviteeId && !$0.email.isEmpty }) { return p.email }
        return "A Beebeeb account"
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
        if let st = InviteDebug.ownerStage { return st == "fail" ? .failed("You're offline. Check your connection and try again.") : .done }
        #endif
        return await Task.detached {
            do {
                if info.changed, let u = info.userId { try s.peerRepin(email: email, userId: u, compared: true, keyFp: info.keyFp) }
                try s.approveInvite(vaultId: vault, inviteId: id, email: email, compared: true, keyFp: info.keyFp)
                return .done
            } catch {
                let m = AppModel.message(error)
                if let o = CompareCodec.outcome(for: m, pin: nil) {
                    // A key the pin store does not hold yet comes back as a compare; carry the invitee for a later re-pin.
                    if case .compare(var i) = o, i.changed { i.userId = i.userId ?? r.inviteeId; return .compare(i) }
                    return o
                }
                return .failed(m)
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
        if let err { return .failed(Self.isOffline(err) ? "You're offline. Nothing changed: the invite is still there. Try again when you're online." : err) }
        sentTo[id] = nil; ownerSeen[id] = nil; ownerNotice = nil
        return .done
    }

    #if DEBUG
    func stageOwner(_ st: String, vault: String, app: AppModel) {
        let me = VaultMember(userId: "me", email: app.email.isEmpty ? "anna@northwind.studio" : app.email, role: "owner")
        func inv(_ status: String) -> InviteRow { InviteRow(id: "dbg-o", vaultId: vault, role: "editor", status: status, inviteeId: status == "pending" ? "" : "dbg-i") }
        sentTo["dbg-o"] = "lena@kestrel.io"
        members = [me]; gone = []; ownerNotice = nil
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

/// Banner for invite news: green (done), red (error), grey (info, with a clock when waiting) or amber (needs you).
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
            Image(systemName: sym).font(.system(size: 15, weight: .semibold)).foregroundStyle(c).padding(.top, 2)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 15, weight: .semibold)).foregroundStyle(t.text)
                if !text.isEmpty { Text(text).font(.system(size: 15)).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true) }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
        .background(bg, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}

/// A grey "pill" label (Pending, To approve, Declined, Can edit, Owner, you).
private struct InvitePill: View {
    @Environment(\.theme) private var t
    let text: String
    var warn = false
    var ok = false
    var body: some View {
        let c: Color = warn ? t.accentDeep : ok ? t.green : t.textSecondary
        Text(text).font(.system(size: 12, weight: .medium)).foregroundStyle(c).padding(.horizontal, 8).padding(.vertical, 3)
            .background(warn ? t.accent.opacity(0.28) : ok ? t.green.opacity(0.16) : t.badge, in: Capsule())
    }
}

private struct PersonLine: View {
    @Environment(\.theme) private var t
    let initial: String
    let title: String
    var sub: String?
    let pill: InvitePill
    var body: some View {
        HStack(spacing: 12) {
            Text(initial.uppercased()).font(.system(size: 14, weight: .semibold)).frame(width: 34, height: 34).background(t.tile, in: Circle())
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 17)).lineLimit(1).truncationMode(.middle)
                if let sub { Text(sub).font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(1) }
            }
            Spacer(minLength: 8)
            pill
        }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 56)
    }
}

private func inviteCard<C: View>(_ t: Theme, @ViewBuilder _ c: () -> C) -> some View {
    VStack(spacing: 0, content: c)
        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
        .clipShape(RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
}

/// A bordered full-width button (Cancel the invite, Invite again).
private struct GhostWide: View {
    @Environment(\.theme) private var t
    let title: String
    let id: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Text(title).font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(t.text)
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.separatorStrong, lineWidth: 0.5))
        }.buttonStyle(.plain).accessibilityIdentifier(id)
    }
}

/// The Whole vault row at the top of the invite sheets (PI-21m, PI-21q).
private struct VaultCard: View {
    @Environment(\.theme) private var t
    let name: String
    let items: Int
    var role: String?
    var person: (initial: String, email: String, sub: String)?
    var body: some View {
        inviteCard(t) {
            HStack(spacing: 12) {
                Image(systemName: "building.2").font(.system(size: 15)).foregroundStyle(t.textSecondary).frame(width: 32, height: 32)
                    .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                VStack(alignment: .leading, spacing: 1) {
                    Text(name).font(.system(size: 17)).accessibilityIdentifier("invite-vault-name")
                    Text("Whole vault · \(itemsWord(items))").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                }
                Spacer(minLength: 8)
                if let role { InvitePill(text: InviteMap.roleWord(role)) }
            }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60)
            if let p = person {
                Divider().overlay(t.separator).padding(.leading, 58)
                HStack(spacing: 12) {
                    Text(p.initial.uppercased()).font(.system(size: 14, weight: .semibold)).frame(width: 34, height: 34).background(t.tile, in: Circle())
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.email).font(.system(size: 17)).lineLimit(1).truncationMode(.middle)
                        Text(p.sub).font(.system(size: 15)).foregroundStyle(t.textSecondary)
                    }
                    Spacer(minLength: 0)
                }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60)
            }
        }
    }
}

/// PI-21n / 21p / 21t / 21v / 21w: the owner's Sharing view of a vault, with its open invites.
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

    private var accepted: [InviteRow] { shares.vaultInvites.filter { InviteMap.stage($0) == .accepted } }
    private var pending: [InviteRow] { shares.vaultInvites.filter { InviteMap.stage($0) == .invited } }
    private func owner(_ m: VaultMember) -> Bool { m.role == "owner" }
    private func isMe(_ m: VaultMember) -> Bool { m.email.lowercased() == app.email.lowercased() || m.userId == "me" }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            banner
            Text("PEOPLE WITH ACCESS").font(.system(size: 13)).tracking(0.4).foregroundStyle(t.textTertiary).padding(.leading, 16)
            inviteCard(t) {
                ForEach(Array(shares.members.enumerated()), id: \.element.id) { i, m in
                    PersonLine(initial: String(m.email.prefix(1)), title: m.email.isEmpty ? "A Beebeeb account" : m.email,
                               sub: owner(m) ? nil : memberSub(m),
                               pill: owner(m) ? InvitePill(text: isMe(m) ? "Owner, you" : "Owner") : InvitePill(text: InviteMap.roleWord(m.role), ok: true))
                    if i < shares.members.count - 1 || !rows.isEmpty { Divider().overlay(t.separator).padding(.leading, 58) }
                }
                ForEach(Array(rows.enumerated()), id: \.element.id) { i, r in
                    row(r)
                    if i < rows.count - 1 { Divider().overlay(t.separator).padding(.leading, 58) }
                }
            }.accessibilityIdentifier("sharing-people")
            actions
        }
        .sheet(item: $approving) { r in
            ApproveInviteSheet(invite: r, vaultName: vaultName, itemCount: itemCount).environmentObject(app).environmentObject(shares).environment(\.theme, t)
        }
        .sheet(item: $cancelling) { r in
            CancelInviteSheet(invite: r, vaultName: vaultName).environmentObject(app).environmentObject(shares).environment(\.theme, t)
        }
        .onAppear {
            #if DEBUG
            if InviteDebug.ownerStage == "cancel" { cancelling = shares.vaultInvites.first }
            else if let st = InviteDebug.ownerStage, ["compare", "match", "mismatch", "verified", "fail"].contains(st) { approving = shares.vaultInvites.first }
            #endif
        }
    }

    private var rows: [InviteRow] { shares.vaultInvites + shares.gone }

    private func memberSub(_ m: VaultMember) -> String? {
        if let p = shares.pinList.first(where: { $0.userId == m.userId && $0.compared }), let d = p.date { return "Key compared \(CompareCodec.day(d))" }
        return nil
    }

    private func row(_ r: InviteRow) -> some View {
        let label = shares.ownerLabel(r)
        let st = InviteMap.stage(r)
        let pill: InvitePill = {
            switch st {
            case .invited: return InvitePill(text: "Pending")
            case .accepted: return InvitePill(text: "To approve", warn: true)
            case .ready: return InvitePill(text: "Approved", ok: true)
            case .expired: return InvitePill(text: "Expired")
            case .declined: return InvitePill(text: "Declined")
            }
        }()
        let role = InviteMap.roleWord(r.role)
        return PersonLine(initial: String(label.prefix(1)), title: label, sub: st == .accepted ? "Accepted · \(role)" : role, pill: pill)
            .accessibilityElement(children: .combine).accessibilityIdentifier("sharing-invite-\(label)")
    }

    @ViewBuilder private var banner: some View {
        if let a = accepted.first {
            let who = shares.ownerLabel(a)
            InviteBanner(kind: .warn, title: "\(who) accepted your invite",
                         text: "Compare a safety number with them, then approve. Nothing in \(vaultName) is shared until you do.", id: "owner-notice")
        } else if let n = shares.ownerNotice {
            InviteBanner(kind: n.kind, title: n.title, text: n.text, id: n.id)
        } else if let p = pending.first {
            InviteBanner(kind: .info, icon: "clock", title: "Waiting for \(shares.ownerLabel(p)) to accept",
                         text: "They see it in Shared with me. After they accept, you compare a safety number and approve. Nothing is shared until then.", id: "owner-notice")
        }
    }

    @ViewBuilder private var actions: some View {
        if let a = accepted.first {
            Button { approving = a } label: {
                HStack(spacing: 8) { Image(systemName: "shield").font(.system(size: 15, weight: .semibold)); Text("Compare and approve").font(.system(size: 17, weight: .semibold)) }
                    .frame(maxWidth: .infinity).frame(height: 50).background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl)).foregroundStyle(t.accentTextOn)
            }.buttonStyle(.plain).accessibilityIdentifier("invite-compare-approve")
            if InviteWired.cancel {
            Button { cancelling = a } label: {
                Text("Cancel the invite").font(.system(size: 17, weight: .semibold)).foregroundStyle(t.textSecondary).frame(maxWidth: .infinity).frame(height: 44)
            }.buttonStyle(.plain).accessibilityIdentifier("invite-cancel")
            }
        } else if let p = pending.first {
            if InviteWired.cancel { GhostWide(title: "Cancel the invite", id: "invite-cancel") { cancelling = p } }
        } else if !shares.gone.isEmpty {
            GhostWide(title: "Invite again", id: "invite-again") { shares.gone = []; shares.ownerNotice = nil; onInviteAgain() }
        } else {
            GhostWide(title: "Invite someone", id: "invite-again", action: onInviteAgain)
        }
    }
}

/// PI-21q..21u / 21x: compare the invitee's safety number, then approve.
struct ApproveInviteSheet: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let invite: InviteRow
    let vaultName: String
    let itemCount: Int
    @State private var info: CompareInfo?
    @State private var phase: ComparePhase = .ask
    @State private var verified: Date??   // .some(date?) when this device compared this person before
    @State private var working = false
    @State private var error: String?
    @State private var safetyFailed = false

    private var label: String { shares.ownerLabel(invite) }
    private var canApprove: Bool { info != nil && !working && (phase == .matched || verified != nil) }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    if let error {
                        InviteBanner(kind: .err, title: "Couldn't approve",
                                     text: ShareModel.isOffline(error) ? "Pass couldn't reach Beebeeb. Nothing was shared. Try again when you're online." : error, id: "approve-error")
                    }
                    VaultCard(name: vaultName, items: itemCount, role: invite.role, person: (String(label.prefix(1)), label, "Accepted your invite"))
                    if let info {
                        if verified != nil, phase != .mismatch {
                            VerifiedCard(email: label, date: verified.flatMap { $0 })
                        } else {
                            CompareCard(info: info, email: label, phase: phase,
                                        onMatch: { phase = .matched }, onMismatch: { phase = .mismatch },
                                        onUndo: { phase = .ask }, onAgain: { phase = .ask }, vaultName: vaultName)
                        }
                    } else if safetyFailed {
                        InviteBanner(kind: .err, title: "Couldn't load their safety number",
                                     text: "Pass couldn't reach Beebeeb. Nothing was shared. Try again when you're online.", id: "safety-error")
                        Button { Task { await load() } } label: {
                            Text("Try again").font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 44).foregroundStyle(t.text)
                        }.buttonStyle(.plain).accessibilityIdentifier("safety-retry")
                    } else {
                        ProgressView().frame(maxWidth: .infinity).padding(.vertical, 30)
                    }
                    Label("Approve re-encrypts \(vaultName) for them; Beebeeb can't read it.", systemImage: "info.circle")
                        .font(.system(size: 15)).foregroundStyle(t.textSecondary).padding(12).frame(maxWidth: .infinity, alignment: .leading)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                    Button { Task { await approve() } } label: {
                        ZStack {
                            if working { ProgressView().tint(t.accentTextOn) }
                            else { Text(error == nil ? "Approve" : "Try again").font(.system(size: 17, weight: .semibold)) }
                        }.frame(maxWidth: .infinity).frame(height: 50)
                            .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl)).foregroundStyle(t.accentTextOn)
                    }.buttonStyle(.plain).disabled(!canApprove).opacity(canApprove ? 1 : 0.5).accessibilityIdentifier("approve-submit")
                }.padding(16)
            }
            .background(t.surface)
            .navigationTitle("Approve invite").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Cancel") { dismiss() }.accessibilityIdentifier("approve-cancel") } }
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
        if InviteDebug.ownerStage == "fail" { error = "You're offline. Check your connection and try again." }
        #endif
    }

    private func approve() async {
        guard let info else { return }
        working = true; error = nil; defer { working = false }
        switch await shares.approve(invite, info: info, app: app) {
        case .done:
            shares.ownerNotice = InviteNotice(kind: .ok, title: "\(label) can now open \(vaultName)",
                                              text: "Approved. The vault was re-encrypted for them; Beebeeb can't read it.", id: "owner-notice")
            await shares.refreshOwner(app: app, vault: invite.vaultId)
            dismiss()
        case .compare(let i):
            // Their key changed since it was pinned: compare the new number first.
            self.info = i; phase = .ask; verified = nil
        case .unknownRecipient: error = "No Beebeeb account for this address."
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
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Cancel the invite?").font(.system(size: 28, weight: .bold)).accessibilityIdentifier("cancel-invite-heading")
                        Text("\(label) can't accept it any more. Nothing was shared, so nothing is removed.").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    }
                    if let error { InviteBanner(kind: .err, title: "Couldn't cancel the invite", text: error, id: "cancel-invite-error") }
                    Text("PEOPLE WITH ACCESS").font(.system(size: 13)).tracking(0.4).foregroundStyle(t.textTertiary).padding(.leading, 16)
                    inviteCard(t) {
                        ForEach(Array(shares.members.enumerated()), id: \.element.id) { _, m in
                            PersonLine(initial: String(m.email.prefix(1)), title: m.email, pill: InvitePill(text: m.role == "owner" ? "Owner, you" : InviteMap.roleWord(m.role)))
                            Divider().overlay(t.separator).padding(.leading, 58)
                        }
                        PersonLine(initial: String(label.prefix(1)), title: label, sub: InviteMap.roleWord(invite.role), pill: InvitePill(text: "Pending"))
                    }
                    Button { Task { await run() } } label: {
                        ZStack {
                            if working { ProgressView().tint(.white) } else { Text(error == nil ? "Cancel the invite" : "Try again").font(.system(size: 17, weight: .semibold)) }
                        }.frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(.white).background(t.red, in: RoundedRectangle(cornerRadius: Radius.xl))
                    }.buttonStyle(.plain).disabled(working).accessibilityIdentifier("cancel-invite-confirm")
                }.padding(16)
            }
            .background(t.surface)
            .navigationTitle("Cancel invite").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Back") { dismiss() }.accessibilityIdentifier("cancel-invite-back") } }
        }
        .presentationDetents([.large])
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
    private var name: String { invite.vaultName ?? "this vault" }
    private var from: String { senderLabel(invite.inviterEmail) }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Decline \(name)?").font(.system(size: 28, weight: .bold)).accessibilityIdentifier("decline-heading")
                        Text("\(from) invited you to this vault.").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    }
                    if let error { InviteBanner(kind: .err, title: "Couldn't decline", text: error, id: "decline-error") }
                    inviteCard(t) {
                        line("lock", "Nothing is shared", "You don't get access to its items.")
                        Divider().overlay(t.separator).padding(.leading, 56)
                        line("person.2", "\(from) is told", "Only they can invite you again.")
                    }
                    Button { Task { await run() } } label: {
                        ZStack {
                            if working { ProgressView().tint(.white) } else { Text(error == nil ? "Decline invite" : "Try again").font(.system(size: 17, weight: .semibold)) }
                        }.frame(maxWidth: .infinity).frame(height: 50).foregroundStyle(.white).background(t.red, in: RoundedRectangle(cornerRadius: Radius.xl))
                    }.buttonStyle(.plain).disabled(working).accessibilityIdentifier("decline-confirm")
                }.padding(16)
            }
            .background(t.surface)
            .navigationTitle("Decline invite").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Cancel") { dismiss() }.foregroundStyle(t.textSecondary).accessibilityIdentifier("decline-cancel") } }
        }
        .presentationDetents([.height(error == nil ? 470 : 580)])
    }

    private func line(_ icon: String, _ title: String, _ sub: String) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).font(.system(size: 17)).foregroundStyle(t.textSecondary).frame(width: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 17))
                Text(sub).font(.system(size: 15)).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 14).padding(.vertical, 10)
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
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    let invite: InviteRow
    private var name: String { invite.vaultName ?? "Shared vault" }
    private var from: String { senderLabel(invite.inviterEmail) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                HStack(spacing: 14) {
                    Image(systemName: "person.2").font(.system(size: 26)).foregroundStyle(t.textSecondary).frame(width: 44, height: 44)
                        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name).font(.system(size: 28, weight: .bold))
                        Text("\(from) · \(InviteMap.roleWord(invite.role))").font(.system(size: 17)).foregroundStyle(t.textSecondary)
                    }
                }.padding(.top, 8)
                InviteBanner(kind: .info, icon: "clock", title: "Waiting for \(from) to approve",
                             text: "You accepted. Nothing in \(name) is shared with you until they compare this safety number with you and approve.", id: "waiting-banner")
                if !invite.acceptedHere {
                    InviteBanner(kind: .info, icon: "iphone", title: "Accepted on another device",
                                 text: "You accepted this invite on another device. Once \(from) approves, \(name) opens there. Open Pass on that device to finish.", id: "other-device-banner")
                } else {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Safety number").font(.system(size: 13)).foregroundStyle(t.textSecondary)
                    if let d = shares.inviteNumbers[invite.id] {
                        FingerprintGroups(groups: d.split(separator: " ").map(String.init))
                    } else { ProgressView() }
                    Text("When \(from) asks, read these out loud: in person, or on a call they started.").font(.system(size: 15)).foregroundStyle(t.textSecondary)
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                    .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                    .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
                    .accessibilityIdentifier("waiting-number")
                }
                Text("\(name) opens on this iPhone once they approve. You can leave this screen.").font(.system(size: 15)).foregroundStyle(t.textSecondary).padding(.horizontal, 4)
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .background(t.surface).navigationTitle("").navigationBarTitleDisplayMode(.inline)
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
        eq(finishFailure("x invite_not_accepted y", sender: "n@k.io")?.title, "This invite wasn't accepted on this iPhone", "not accepted text")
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
