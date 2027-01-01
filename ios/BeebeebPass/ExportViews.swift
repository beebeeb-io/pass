import BeebeebWide
import SwiftUI

/// Export from Settings: an encrypted Beebeeb backup (file password) or an unencrypted CSV (after the account
/// password and a plain-text warning). The bytes go to the share sheet only; the app writes them to a private temp
/// folder, never to a shared location, and wipes buffer and file when the sheet closes.
struct ExportView: View {
    enum Kind: Hashable { case backup, csv }

    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @State private var kind: Kind = .backup
    @State private var vaultId: String?
    @State private var filePassword = ""
    @State private var again = ""
    @State private var accountPassword = ""
    @State private var confirmCsv = false
    @State private var busy = false
    @State private var err: String?
    @State private var shared: SharedFile?
    @State private var gate: IdentityRequest?
    @State private var reads: ReadsRequest?
    @State private var missing: [MissingFile] = []
    @State private var showMissing = false
    /// Logins AutoFill could not save yet: they are not in an exported file.
    @State private var waiting = 0
    @State private var onScreen = false
    @State private var left = 0

    /// The vault of the file. Nil when it went away (travel mode, left): then the person picks another one.
    private var vault: VaultInfo? { vaultId == nil ? app.selected ?? app.vaults.first : app.vaults.first { $0.id == vaultId } }

    /// Items of the vault this version can't read: they are not in an exported file as they are now.
    nonisolated private static func unread(_ s: PassSession, _ id: String) -> Int {
        Decode.unread((try? s.itemsNow(vaultId: id)) ?? (try? s.pullItems(vaultId: id, since: 0)) ?? "")
    }

    /// The core refuses a file password below "strong" (score 4): the zip key is cheap to brute-force, so the password carries it.
    private var strong: Bool {
        guard let j = try? strength(password: filePassword), let o = try? JSONSerialization.jsonObject(with: Data(j.utf8)) as? [String: Any] else { return false }
        return ((o["score"] as? Int) ?? 0) >= 4
    }
    private var backupReady: Bool { strong && filePassword == again }
    private var csvReady: Bool { !accountPassword.isEmpty }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.lg) {
                if app.vaults.count > 1 || vaultId != nil && vault == nil { vaultPicker }
                Picker("Format", selection: $kind) {
                    Text("Encrypted Pass file").tag(Kind.backup)
                    Text("CSV, unencrypted").tag(Kind.csv)
                }.pickerStyle(.segmented).accessibilityIdentifier("export-kind")
                if kind == .backup { backupForm } else { csvForm }
                exchangeRow
                if left > 0 {
                    Text(verbatim: left == 1 ? String(localized: "1 item needs a newer version of Pass and is not in this file as it is now. Update Pass and export again before you delete anything.") : String(localized: "\(left) items need a newer version of Pass and are not in this file as they are now. Update Pass and export again before you delete anything."))
                        .font(.subheadline).foregroundStyle(t.redText).fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("export-unread")
                }
                ErrorLine(text: err)
            }.padding(.horizontal, 20).padding(.vertical, Space.md)
        }
        .bbColumn(680)
        .navigationTitle("Export").navigationBarTitleDisplayMode(.inline)
        .bbSheet(item: $shared, onDismiss: {
            ExportFiles.sweep()
            if !missing.isEmpty { showMissing = true }
        }) { f in ShareFileSheet(url: f.url) { ExportFiles.remove(f.url); shared = nil } }
        .alert(MissingFiles.title(missing.count), isPresented: $showMissing) {
            Button("OK", role: .cancel) { missing = [] }
        } message: { Text(verbatim: MissingFiles.text(missing.map(\.file))) }
        .alert("Export as plain text?", isPresented: $confirmCsv) {
            Button("Export CSV", role: .destructive) { Task { await runCsv() } }
            Button("Cancel", role: .cancel) {}
        } message: { Text("The file holds your passwords unencrypted. Anyone who gets it can read them. It is not a full copy: \(ExportCopy.csvLeavesOut) Delete it once you are done.") }
        .onDisappear { onScreen = false }
        .onAppear { onScreen = true; ExportFiles.sweep(); if vaultId == nil { vaultId = vault?.id } }
        .identityGate($gate)
        .readsGate($reads)
        .task { await countWaiting() }
        .accessibilityIdentifier("export-screen")
    }

    private var vaultPicker: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("VAULT").font(.footnote).foregroundStyle(t.textTertiary).padding(.leading, 16)
            Menu {
                ForEach(app.vaults) { v in Button(v.name) { vaultId = v.id; left = 0 } }
            } label: {
                HStack {
                    Text(vault?.name ?? String(localized: "Choose a vault", comment: "No vault is picked yet")).font(.body)
                    Spacer()
                    Image(systemName: "chevron.up.chevron.down").font(.footnote).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
                }.padding(.horizontal, 16).padding(.vertical, 14).card(t).foregroundStyle(t.text)
            }.accessibilityIdentifier("export-vault")
        }
    }

    private func notice(_ icon: String, _ title: String, _ body: String, id: String, warn: Bool) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: icon).font(.body).foregroundStyle(warn ? t.red : t.textSecondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.callout.weight(.semibold))
                Text(body).font(.callout).foregroundStyle(t.textSecondary)
            }
            Spacer(minLength: 0)
        }.padding(14).background(warn ? t.red.opacity(0.12) : t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }

    private var backupForm: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            notice("shield", String(localized: "Encrypted with a password you choose"),
                   String(localized: "Only that password opens the file. Beebeeb can't recover it."), id: "export-backup-note", warn: false)
            BBField(label: String(localized: "File password"), icon: "lock", text: $filePassword, secure: true, id: "export-file-password") { EmptyView() }
            BBField(label: String(localized: "Repeat the file password"), icon: "lock", text: $again, secure: true, id: "export-file-password-again") { EmptyView() }
            if !again.isEmpty && filePassword != again {
                Text("The two passwords differ.").font(.subheadline).foregroundStyle(t.redText).accessibilityIdentifier("export-mismatch")
            } else {
                Text("Use a long, unusual password. Short or common ones are refused.").font(.subheadline).foregroundStyle(filePassword.isEmpty || strong ? t.textTertiary : t.redText).accessibilityIdentifier("export-strength")
            }
            PrimaryButton(title: String(localized: "Export backup"), busy: busy, id: "export-backup", action: askBackup)
                .modifier(SaveKey(name: "Export backup", action: askBackup))
                .disabled(!backupReady || busy || vault == nil)
            waitingNote
        }
    }

    /// The file holds the 12 words too, so it asks first: here, or with the question that opens the reads.
    private func askBackup() {
        if app.syncStopped, !PassAccessStore.readsOpen {
            reads = ReadsRequest(title: String(localized: "Export")) { await runBackup() }
        } else {
            gate = .destructive("reauth-export", title: String(localized: "Export"),
                                reason: String(localized: "We ask again because the file holds your passwords.")) { _ in await runBackup() }
        }
    }

    @ViewBuilder private var waitingNote: some View {
        if let w = waitingText {
            Text(verbatim: w).font(.subheadline).foregroundStyle(t.textTertiary)
                .fixedSize(horizontal: false, vertical: true).accessibilityIdentifier("export-waiting")
        }
    }

    private var waitingText: String? {
        let paid = app.mayWrite   // then something else than the plan holds them back
        switch waiting {
        case 0: return nil
        case 1: return paid ? String(localized: "1 password is not in your vault yet, so it is not in this file.")
            : String(localized: "1 password is not in your vault yet, so it is not in this file. Pass saves it when you have a plan again.")
        default: return paid ? String(localized: "\(waiting) passwords are not in your vault yet, so they are not in this file.")
            : String(localized: "\(waiting) passwords are not in your vault yet, so they are not in this file. Pass saves them when you have a plan again.")
        }
    }

    private func countWaiting() async {
        let s = app.session, local = app.localUnlocked
        let n = await Task.detached(priority: .utility) { local ? 0 : UnsavedLogins.list(session: s).count }.value
        guard app.session === s else { return }
        waiting = n
    }

    private var csvForm: some View {
        VStack(alignment: .leading, spacing: Space.lg) {
            notice("exclamationmark.triangle", String(localized: "Plain text"),
                   String(localized: "A CSV holds every password unencrypted. Prefer the encrypted file unless another app needs a CSV."),
                   id: "export-csv-warning", warn: true)
            notice("list.bullet.rectangle", String(localized: "Not a full copy"), [ExportCopy.csvHolds, ExportCopy.csvLeavesOut, ExportCopy.csvCells].joined(separator: "\n\n"),
                   id: "export-csv-omits", warn: false)
            BBField(label: app.localUnlocked ? String(localized: "Your vault password") : String(localized: "Your account password"), icon: "lock",
                    text: $accountPassword, secure: true, id: "export-account-password") { EmptyView() }
            Text("We ask again because the file holds your passwords.").font(.subheadline).foregroundStyle(t.textTertiary)
            PrimaryButton(title: String(localized: "Export CSV"), busy: busy, id: "export-csv") { confirmCsv = true }
                .modifier(SaveKey(name: "Export CSV") { confirmCsv = true })
                .disabled(!csvReady || busy || vault == nil)
            waitingNote
        }
    }

    /// Credential Exchange: straight to another app through iOS, no file; the account (or vault) password first, as
    /// the CSV export asks: the move carries every password and passkey private key.
    private var exchangeRow: some View {
        Button { askExchange() } label: {
            HStack(spacing: 14) {
                Image(systemName: "arrow.up.forward.app").font(.title3.weight(.light)).foregroundStyle(t.textSecondary).frame(width: 28).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Export to another app").font(.body)
                    Text("Passwords and passkeys, no file").font(.callout).foregroundStyle(t.textTertiary)
                }
                Spacer()
                Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
            }.padding(.horizontal, 16).padding(.vertical, 12).card(t).contentShape(Rectangle())
        }.buttonStyle(.plain).hoverEffect(.highlight).foregroundStyle(t.text).disabled(busy || vault == nil).accessibilityIdentifier("export-to-app")
    }

    private func askExchange() {
        gate = IdentityRequest(sheetId: "reauth-cxf", title: String(localized: "Export to another app"),
                               message: String(localized: "We ask again because this hands over your passwords and passkeys."),
                               button: String(localized: "Continue")) { token in
            if app.syncStopped && !PassAccessStore.readsOpen {
                if let e = await app.openReads(token) { err = e; return }
            }
            await runExchange()
        }
    }

    private func runExchange() async {
        guard let v = vault else { return }
        let job = LongJob.begin("pass-export-app"); defer { LongJob.end(job) }
        busy = true; defer { busy = false }
        do {
            try await CredentialExchange.export(session: app.session, vaultIds: [v.id]); err = nil
            let s = app.session, id = v.id; left = await Task.detached { Self.unread(s, id) }.value
        }
        catch CredentialExchange.Failure.cancelled { err = nil }
        catch { err = String(localized: "The move to the other app didn't finish. Nothing was changed in Pass.") }
    }

    private func hand(_ bytes: [UInt8], name: String) {
        var bytes = bytes
        defer { ExportFiles.wipe(&bytes) }
        guard onScreen else { return }   // nobody is left to share the file, or to remove it
        if let u = ExportFiles.write(bytes, name: name) { shared = SharedFile(url: u); err = nil }
        else { err = String(localized: "The file could not be written. Try again.") }
    }

    private func runBackup() async {
        guard let v = vault, backupReady else { return }
        let job = LongJob.begin("pass-export-backup"); defer { LongJob.end(job) }
        busy = true; defer { busy = false }
        let s = app.session, id = v.id, pw = filePassword
        do {
            let out = try await Task.detached(priority: .userInitiated) { () -> (bytes: [UInt8], missing: [MissingFile], left: Int) in
                let r = try s.exportEncryptedReport(vaultIds: [id], filePassword: pw)
                return ([UInt8](r.file), r.missing, Self.unread(s, id))
            }.value
            missing = out.missing
            left = out.left
            hand(out.bytes, name: "beebeeb-pass-backup.bbpass")
            filePassword = ""; again = ""
        } catch {
            if case PassFfiError.Failed(let m) = error, m.contains("too weak") {
                err = String(localized: "That file password is too easy to guess. Use a longer one, such as four unrelated words.")
            } else { err = AppModel.message(error) }
        }
    }

    private func runCsv() async {
        guard let v = vault else { return }
        let job = LongJob.begin("pass-export-csv"); defer { LongJob.end(job) }
        busy = true; defer { busy = false }
        let s = app.session, id = v.id, pw = accountPassword, local = app.localUnlocked
        let stopped = app.syncStopped && !PassAccessStore.readsOpen
        do {
            let out = try await Task.detached(priority: .userInitiated) { () -> (data: Data, left: Int) in
                // The offline vault has no account to step up against: its own password is asked, and the core
                // takes any non-empty token there.
                let token = try PasswordCheck.token(session: s, local: local, password: pw)
                if stopped { _ = try s.openExport(confirmToken: token); PassAccessStore.openReads() }
                let data = Data(try s.exportCsv(vaultIds: [id], confirmToken: token))
                return (data, Self.unread(s, id))
            }.value
            left = out.left
            hand([UInt8](out.data), name: "beebeeb-pass-export.csv")
            accountPassword = ""
        } catch {
            err = PasswordCheck.isWrongPassword(error) ? String(localized: "Incorrect password. Nothing was exported.") : AppModel.message(error)
        }
    }
}

/// What a CSV holds and does not hold: core's `export::csv_of`, in words. Keep the two in step.
enum ExportCopy {
    static let csvHolds = String(localized: "A CSV has one row per item: its title, type, user name or email, password, first website, one-time code secret, notes, tags and vault.",
                                 comment: "Export: what a CSV holds")
    static let csvLeavesOut = String(localized: "It leaves out card details, identity and document details, server addresses and keys, your own fields, further websites, passkeys, files, items in Trash and your Beebeeb Pass entry.",
                                     comment: "Export: what a CSV leaves out")
    static let csvCells = String(localized: "Passwords are written exactly as they are. Any other text that starts with = + - or @ gets an apostrophe in front, so a spreadsheet doesn't run it.",
                                 comment: "Export: how a CSV writes its cells")
}

/// Export files live in their own temp folder, are written with complete file protection and removed when the share
/// sheet closes; leftovers (a crash mid-share) are swept when the screen opens.
enum ExportFiles {
    private static let prefix = "export-"

    static func write(_ bytes: [UInt8], name: String, in base: URL = FileManager.default.temporaryDirectory) -> URL? {
        let dir = base.appendingPathComponent(prefix + UUID().uuidString, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let u = dir.appendingPathComponent(name)
            try Data(bytes).write(to: u, options: [.atomic, .completeFileProtection])
            return u
        } catch { return nil }
    }

    static func remove(_ file: URL) { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }

    static func sweep(in base: URL = FileManager.default.temporaryDirectory) {
        let all = (try? FileManager.default.contentsOfDirectory(at: base, includingPropertiesForKeys: nil)) ?? []
        for u in all where u.lastPathComponent.hasPrefix(prefix) { try? FileManager.default.removeItem(at: u) }
    }

    /// Overwrites the buffer with zeros so the plaintext does not outlive the handoff.
    static func wipe(_ bytes: inout [UInt8]) {
        bytes.withUnsafeMutableBytes { if let p = $0.baseAddress { memset_s(p, $0.count, 0, $0.count) } }
        bytes.removeAll()
    }
}
