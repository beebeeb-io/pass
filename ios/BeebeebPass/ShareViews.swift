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
        if let c = r.3 { sharedVaults = r.2; vaultCounts = c }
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
        if wasSelected { app.selected = nil; app.items = [] }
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
        return await Task.detached {
            do { try s.invite(vaultId: vault, email: email, roleName: role); return .done }
            catch {
                let m = AppModel.message(error)
                return CompareCodec.outcome(for: m, pin: nil) ?? .failed(m)
            }
        }.value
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
    @State private var email = ""
    @State private var canEdit = false
    @State private var wholeVault = false
    @State private var working = false
    @State private var error: String?
    @State private var done: String?
    @State private var compare: CompareInfo?
    @State private var phase: ComparePhase = .ask
    @State private var unknown = false
    @State private var pins: [PeerPin] = []

    private var valid: Bool { email.contains("@") && email.contains(".") }
    private var typed: String { email.trimmingCharacters(in: .whitespaces).lowercased() }
    private var verifiedPin: PeerPin? { pins.first { $0.compared && $0.email == typed } }
    /// Share stays off while a compare is open and not confirmed.
    private var canShare: Bool { valid && !working && (wholeVault || compare == nil || phase == .matched) }
    private var vaultName: String { app.selected?.name ?? "the vault" }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.md) {
                    if let done {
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
                        .onChange(of: wholeVault) { _, _ in compare = nil; phase = .ask; unknown = false; error = nil }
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
                        if !unknown { Label(wholeVault ? "The recipient needs a Beebeeb account. They get every item in \(vaultName), re-encrypted for them, once they accept and you confirm their key."
                              : "The recipient needs a Beebeeb account. They get \(row.item.title) re-encrypted for them; Beebeeb can't read it.",
                              systemImage: "info.circle")
                            .font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(12)
                            .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl)) }
                        if let error {
                            Text(error).font(.system(size: 13)).foregroundStyle(t.redText).accessibilityIdentifier("share-error")
                        }
                        if !unknown { Button { Task { await send() } } label: {
                            Text(working ? "Sharing." : "Share").font(.system(size: 17, weight: .semibold)).frame(maxWidth: .infinity).frame(height: 50)
                                .background(t.accent, in: RoundedRectangle(cornerRadius: Radius.xl)).foregroundStyle(t.accentTextOn)
                        }.disabled(!canShare).opacity(canShare ? 1 : 0.5).accessibilityIdentifier("share-submit") }
                    }
                }.padding(16)
            }
            .background(t.surface)
            .task { pins = await shares.pins(app: app) }
            .navigationTitle("Share \(row.item.title)").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button(done == nil ? "Cancel" : "Close") { dismiss() }.accessibilityIdentifier("share-cancel") }
            }
        }
        .presentationDetents([.large])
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
        case .done: done = e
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

/// The two rules of PI-22 on the Vault tab, kept pure so a DEBUG check can run them.
enum SharedGate {
    /// "Shared with me" is reachable with shared items or shared vaults (an account with only a shared vault has no items).
    static func showRow(items: Int, vaults: Int) -> Bool { items > 0 || vaults > 0 }
    static func rowSubtitle(items: Int, vaults: Int) -> String {
        var parts: [String] = []
        if vaults > 0 { parts.append("\(vaults) vault\(vaults == 1 ? "" : "s")") }
        if items > 0 || vaults == 0 { parts.append("\(items) item\(items == 1 ? "" : "s")") }
        return parts.joined(separator: " · ")
    }
    /// A read failed with core's "unknown vault": the selected vault was left. AppModel.message maps it to this text.
    static func isLeftVault(_ error: String?) -> Bool { error == "You left this vault." }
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

    private func itemTarget(_ s: SharedItemRow) -> LeaveTarget { .item(s, title: opened[s.id]?.title ?? "Shared item") }

    var body: some View {
        let vaults = shares.sharedVaults
        let several = vaults.count > 1
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                if let done {
                    NoticeBanner(ok: true, title: done.title, text: done.text, id: "shared-banner")
                }
                if shares.shared.isEmpty && vaults.isEmpty {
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
        .sheet(item: $leaving) { target in
            LeaveSheet(target: target, run: {
                switch target {
                case .item(let r, _): return await shares.leaveItem(r, app: app)
                case .vault(let v, _): return await shares.leaveVault(v, app: app)
                }
            }, onDone: { title, text in done = (title, text) })
            .environment(\.theme, t)
        }
        .task {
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
