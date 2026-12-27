import SwiftUI

/// pass-ios-items-autofill 22: an otpauth:// link (a tapped link, or the one iOS hands the app chosen under Settings >
/// Passwords > Verification Codes > Set Up Codes In) opens "Add verification code". Registering the `otpauth` URL scheme
/// (Info.plist CFBundleURLTypes) is what lists the app there. The link is parsed and checked by the crate (totpState);
/// the whole link is stored as the item's totp, like a scanned QR. The link waits here while the vault is locked.
@MainActor final class AddCodeInbox: ObservableObject {
    static let shared = AddCodeInbox()
    @Published var link: String?

    /// otpauth:// only. otpauth-migration:// (Google Authenticator export) is a different payload and is not handled.
    func receive(_ url: URL) {
        guard url.scheme?.lowercased() == "otpauth" else { return }
        link = url.absoluteString
    }
}

/// Better match first: the issuer in the title or the website, the account as the username. Pure, for the rows' order.
enum AddCodeMatch {
    static func score(_ item: PassItem, issuer: String?, account: String?) -> Int {
        var s = 0
        let title = item.title.lowercased()
        if let i = issuer?.lowercased(), !i.isEmpty {
            if title == i { s += 6 } else if title.contains(i) || i.contains(title) && !title.isEmpty { s += 4 }
            if item.urls.contains(where: { $0.lowercased().contains(i.replacingOccurrences(of: " ", with: "")) }) { s += 3 }
        }
        if let a = account?.lowercased(), !a.isEmpty, let u = item.username?.lowercased() {
            if u == a { s += 5 } else if u.contains(a) || a.contains(u) { s += 2 }
        }
        return s
    }
}

struct AddCodeHost: ViewModifier {
    @ObservedObject var inbox = AddCodeInbox.shared
    @ObservedObject var model: AppModel
    func body(content: Content) -> some View {
        content
            .onOpenURL { inbox.receive($0) }
            #if DEBUG
            // The simulator hands otpauth:// to Apple Passwords (the system's "Set Up Codes In" choice); this feeds the same link in.
            .onAppear { if let s = UserDefaults.standard.string(forKey: "BBDebugOtpauth"), let u = URL(string: s) { inbox.receive(u) } }
            #endif
            .sheet(isPresented: Binding(get: { inbox.link != nil && model.stage == .unlocked }, set: { if !$0 { inbox.link = nil } })) {
                if let link = inbox.link { AddCodeFlow(link: link).environmentObject(model) }
            }
    }
}

struct AddCodeFlow: View {
    let link: String
    @EnvironmentObject var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var t
    @State private var saved: (title: String, secret: String)?
    @State private var replacing: VaultItem?
    /// The picked login turned out to be in Trash: nothing is written before the person chose.
    @State private var inTrash: (row: VaultItem, draft: Draft)?
    /// The picked login is not in the vault any more (deleted for good on another device).
    @State private var deleted = false
    @State private var creating: Draft?
    @State private var showNew = false
    /// The paywall is on top of this sheet: "Couldn't save" waits until it is gone, two at once would lose one.
    @State private var paywallUp = false

    private var state: TotpState? { app.totp(link) }
    private var rows: [(row: VaultItem, score: Int)] {
        let st = state
        return app.items.filter { $0.item.type == "login" }
            .map { ($0, AddCodeMatch.score($0.item, issuer: st?.issuer, account: st?.account)) }
            .sorted { $0.1 != $1.1 ? $0.1 > $1.1 : $0.0.item.title.localizedCaseInsensitiveCompare($1.0.item.title) == .orderedAscending }
    }

    var body: some View {
        NavigationStack {
            Group {
                if let saved { done(saved) }
                else if let st = state { list(st) }
                else {
                    ContentUnavailableView("This isn't a valid setup link", systemImage: "exclamationmark.triangle",
                                           description: Text("Pass can't read a verification code from it."))
                }
            }
            .navigationTitle("Add verification code").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(saved == nil ? "Cancel" : "Done") { dismiss() }.accessibilityIdentifier("addcode-close") } }
            .navigationDestination(isPresented: $showNew) { [creating] in if let d = creating { ItemEditor(draft: d).navigationBarBackButtonHidden(true) } }
            .onChange(of: showNew) { _, on in if !on, creating != nil { dismiss() } }
        }
        .environmentObject(app)
        #if DEBUG
        // Proof driver: BBDebugOtpauthPick=<title> taps that row (simctl cannot tap).
        
        .task {
            guard let t = UserDefaults.standard.string(forKey: "BBDebugOtpauthPick") else { return }
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            if let r = rows.first(where: { $0.row.item.title == t }) { await attach(r.row) }
            NSLog("addcode-debug pick=%@ saved=%d err=%@", t, saved == nil ? 0 : 1, app.error ?? "-")
        }
        #endif
        .confirmationDialog("Replace the code on this login?", isPresented: Binding(get: { replacing != nil }, set: { if !$0 { replacing = nil } }), titleVisibility: .visible) {
            Button("Replace code", role: .destructive) { if let r = replacing { Task { await attach(r, replace: true) } } }
            Button("Cancel", role: .cancel) {}
        }
        .alert(String(localized: "This login is in Trash", comment: "Add verification code: the picked login was moved to Trash on another device"),
               isPresented: Binding(get: { inTrash != nil }, set: { if !$0 { inTrash = nil } }), presenting: inTrash) { picked in
            Button(String(localized: "Restore and save", comment: "Add verification code: takes the login out of Trash with the code in it")) {
                Task { await restore(picked.row, picked.draft) }
            }.accessibilityIdentifier("addcode-restore")
            if let st = state { Button("New login") { startNew(st) }.accessibilityIdentifier("addcode-trash-new") }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("The code is not saved yet. Restore the login with the code, or add the code to a new login.", comment: "Add verification code: the picked login is in Trash")
        }
        .alert(String(localized: "This login was deleted on another device", comment: "Add verification code: the picked login is gone for good"), isPresented: $deleted) {
            if let st = state { Button("New login") { startNew(st) }.accessibilityIdentifier("addcode-deleted-new") }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The code is not saved yet. You can add it to a new login.", comment: "Add verification code: the picked login is gone for good")
        }
        .alert("Couldn't save", isPresented: Binding(get: { app.error != nil && app.paywallSheet == nil && !paywallUp }, set: { if !$0 { app.error = nil } })) { Button("OK") {} } message: { Text(app.error ?? "") }
        .paywallAboveSheet(up: $paywallUp)
    }

    private func list(_ st: TotpState) -> some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 4) {
                    Text(st.issuer ?? st.account ?? "Verification code").font(.headline)
                    if let a = st.account, st.issuer != nil { Text(a).font(.subheadline).foregroundStyle(t.textSecondary) }
                }
            } footer: { Text("Pick the login this code belongs to. The code is saved encrypted with it.") }
            Section("Add to a login") {
                ForEach(rows, id: \.row.id) { r in
                    Button {
                        if r.row.item.totp?.isEmpty == false { replacing = r.row } else { Task { await attach(r.row) } }
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            HStack {
                                Text(r.row.item.title).foregroundStyle(t.text)
                                if r.score >= 4 { Text("Best match").font(.caption2.weight(.semibold)).foregroundStyle(t.textSecondary) }
                            }
                            Text(r.row.item.totp?.isEmpty == false ? "\(r.row.subtitle) \u{00B7} has a code" : r.row.subtitle)
                                .font(.footnote).foregroundStyle(t.textSecondary)
                        }
                    }.accessibilityIdentifier("addcode-row-\(r.row.item.title)")
                }
                Button { startNew(st) } label: { Label("New login", systemImage: "plus") }.accessibilityIdentifier("addcode-new")
            }
        }
    }

    private func done(_ s: (title: String, secret: String)) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
            VStack(spacing: 12) {
                Image(systemName: "checkmark.circle.fill").font(.largeTitle).foregroundStyle(t.text)
                Text("Saved to \(s.title)").font(.headline).accessibilityIdentifier("addcode-saved")
                if let c = app.totp(s.secret) {
                    Text(c.code).font(.system(.largeTitle, design: .monospaced)).accessibilityIdentifier("addcode-code")
                    Text("Changes in \(c.remaining)s").font(.footnote).foregroundStyle(t.textSecondary)
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func startNew(_ st: TotpState) { creating = newDraft(st); showNew = true }

    private func newDraft(_ st: TotpState) -> Draft {
        var d = AppModel.newDraft(.login)
        d.vaultId = app.ownVaultId
        d.title = st.issuer ?? ""
        d.totp = link
        if let a = st.account, let i = d.fields.firstIndex(where: { !$0.hidden && $0.slot == "username" }) { d.fields[i].value = a }
        return d
    }

    /// `replace`: the person agreed to replace the login's code. The stored copy decides whether there is one to ask about:
    /// a code added on another device may not be in this iPhone's list yet.
    private func attach(_ row: VaultItem, replace: Bool = false) async {
        guard let d = await app.draft(for: row) else { deleted = app.error == nil; return }   // nil without an error: deleted for good
        if !replace, !d.totp.isEmpty, d.totp != link { replacing = row; return }
        if d.raw["trashed"] is NSNumber { inTrash = (row, d); return }
        await store(d, in: row)
    }

    /// Takes the login out of Trash with the code in it, in one write.
    private func restore(_ row: VaultItem, _ draft: Draft) async {
        var d = draft
        d.raw.removeValue(forKey: "trashed")
        await store(d, in: row)
    }

    private func store(_ draft: Draft, in row: VaultItem) async {
        var d = draft
        d.totp = link
        if await app.save(d) { saved = (row.item.title, link) }
    }
}
