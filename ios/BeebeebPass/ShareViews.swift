import SwiftUI

/// Share state: vault members (for the avatars on rows) and items shared with this account.
@MainActor
final class ShareModel: ObservableObject {
    @Published var members: [VaultMember] = []
    @Published var shared: [SharedItemRow] = []
    @Published var titles: [String: String] = [:]   // shareId -> item title (opened, decrypted on device)
    @Published var error: String?
    /// Item ids shared out from this device's session (the server has no per-item "shared with" list in the exports).
    @Published var sharedOut: [String: [String]] = [:]

    func refresh(app: AppModel) async {
        let s = app.session, vid = app.selected?.id
        let r: (String?, String?) = await Task.detached {
            (vid.flatMap { try? s.members(vaultId: $0) }, try? s.sharedItems())
        }.value
        if let j = r.0, let m = try? Decode.members(j) { members = m }
        if let j = r.1, let list = try? Decode.shared(j) { shared = list }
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

/// PI-22: items other people shared with this account.
struct SharedWithMeView: View {
    @EnvironmentObject var app: AppModel
    @EnvironmentObject var shares: ShareModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @State private var opened: [String: PassItem] = [:]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.md) {
                if shares.shared.isEmpty {
                    Text("Nothing shared with you yet.").foregroundStyle(t.textTertiary).frame(maxWidth: .infinity).padding(.top, 60)
                        .accessibilityIdentifier("shared-empty")
                }
                if !shares.shared.isEmpty {
                    Text("ITEMS").font(.system(size: 13)).tracking(0.4).foregroundStyle(t.textTertiary).padding(.leading, 16).accessibilityIdentifier("shared-section-items")
                }
                VStack(spacing: 0) {
                    ForEach(Array(shares.shared.enumerated()), id: \.element.id) { i, s in
                        let item = opened[s.id]
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 12) {
                                Text(String((item?.title ?? s.fromEmail).prefix(1)).uppercased()).font(.system(size: 15, weight: .semibold))
                                    .frame(width: 32, height: 32).background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(item?.title ?? "Shared item").font(.system(size: 17)).accessibilityIdentifier("shared-title")
                                    Text(s.fromEmail.contains("@") ? s.fromEmail : "Another Beebeeb account")
                                        .font(.system(size: 15)).foregroundStyle(t.textSecondary).lineLimit(1).truncationMode(.tail)
                                }
                                Spacer(minLength: 8)
                                Text(s.role == "viewer" ? "Can view" : "Can edit").font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(t.textSecondary).padding(.horizontal, 8).padding(.vertical, 3)
                                    .background(t.badge, in: Capsule()).accessibilityIdentifier("shared-role")
                            }
                            if let item {
                                ForEach(item.fields.filter { $0.kind != "hidden" && $0.kind != "pin" && !$0.value.isEmpty }) { f in
                                    Text("\(f.name): \(f.value)").font(.bbMono).foregroundStyle(t.textSecondary).padding(.leading, 44)
                                }
                            }
                        }.padding(.horizontal, 14).padding(.vertical, 10).frame(minHeight: 60).accessibilityElement(children: .contain).accessibilityIdentifier("shared-row-\(s.fromEmail)")
                        if i < shares.shared.count - 1 { Divider().overlay(t.separator).padding(.leading, 58) }
                    }
                }
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            }.padding(.horizontal, 16).padding(.bottom, 40)
        }
        .background(t.surface).navigationTitle("Shared with me").navigationBarTitleDisplayMode(.large)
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
