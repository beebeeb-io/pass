import BeebeebWide
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The way into opening a backup, from anywhere: set `source`, or ask for a file with `pickFile()`. The cover sits on the
/// app root, so a stage change does not close it.
@MainActor
final class OpenBackup: ObservableObject {
    static let shared = OpenBackup()
    @Published var source: BackupSource?
    @Published var picking = false

    func open(_ source: BackupSource) { self.source = source }
    func pickFile() { picking = true }
}

private struct OpenBackupHost: ViewModifier {
    @EnvironmentObject var app: AppModel
    @ObservedObject private var open = OpenBackup.shared

    func body(content: Content) -> some View {
        content
            // Any file: the flow says what is wrong with a wrong one (PI-B06d).
            .fileImporter(isPresented: $open.picking, allowedContentTypes: [.item]) { result in
                if case .success(let url) = result { open.open(.file(url)) }
            }
            .fullScreenCover(item: $open.source) { s in Themed { OpenBackupView(source: s) }.environmentObject(app) }
    }
}

extension View {
    /// Attach once at the app root.
    func openBackupHost() -> some View { modifier(OpenBackupHost()) }
}

/// The vault that is here as a file for the share sheet: its own password or words open it. Works on the files, no session.
enum BackupExport {
    /// Each export has a folder of its own, so one never deletes the file another is sharing. Give the file to `remove`
    /// when the share sheet closes.
    @MainActor static func write() async throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("backup-export-" + UUID().uuidString, isDirectory: true)
        let url = folder.appendingPathComponent("beebeeb-pass.bbpass-backup"), device = UIDevice.current.model
        do {
            try await Task.detached(priority: .userInitiated) {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                _ = try localBackupWriteFile(storage: GroupStorage.shared, path: url.path,
                                             nowMs: Int64(Date().timeIntervalSince1970 * 1000), device: device, wordsOnly: false)
                try FileManager.default.setAttributes([.protectionKey: FileProtectionType.complete], ofItemAtPath: url.path)
            }.value
        } catch {
            remove(url)
            throw error
        }
        return url
    }

    /// `url` is what `write` gave.
    static func remove(_ url: URL?) {
        guard let url else { return }
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }

    static func message(_ error: Error) -> String {
        if case PassFfiError.Failed(let code) = error, BackupError(rawValue: code) == .tooLarge { return BackupCopy.tooLarge }
        return String(localized: "The backup could not be written. Try again.")
    }
}

// MARK: - flow

private enum OpenStep: Equatable {
    case getting(Double?), checking, cant(CantOpen), tooNew, unreachable(BackupProblem?)
    case choose, secret, newPassword, restoring, done
}

private enum CantOpen: Equatable { case damaged, unreadable, passExport, signedIn }

private enum SecretKind: Hashable { case password, words }

/// From a chosen backup to an open vault. Holds what was typed only until the flow ends.
@MainActor
private final class OpenFlow: ObservableObject {
    @Published var step: OpenStep = .checking
    @Published var kind: SecretKind = .password
    @Published var password = ""
    @Published var words = Array(repeating: "", count: 12)
    @Published var newPassword = ""
    @Published var newAgain = ""
    @Published var wrong = false
    @Published var working = false
    @Published var error: String?
    @Published var info: BackupInfo?
    @Published var backUp = true

    private(set) var source: BackupSource
    /// There was an offline vault on this iPhone when the backup was chosen.
    private(set) var replacing = false
    private(set) var usedWords = false
    private var folder: URL?
    private var copy: URL?
    private var loading: Task<Void, Never>?
    /// Locks the app when a failed restore left it looking open over a locked session.
    private var lockOnClose: (() -> Void)?

    init(source: BackupSource) { self.source = source }

    var cloud: BackupFile? { if case .cloud(let f) = source { return f }; return nil }
    /// An iCloud backup opens with the words only, and so does a copy of one taken from Files.
    var wordsOnly: Bool { cloud != nil || info?.passwordOpens == false }
    var phrase: String { words.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.joined(separator: " ") }
    var secretReady: Bool {
        kind == .words ? !words.contains { $0.trimmingCharacters(in: .whitespaces).isEmpty } : !password.isEmpty
    }
    /// The password that unlocks the restored vault.
    var vaultPassword: String { usedWords ? newPassword : password }

    // MARK: before any question

    func start(signedIn: Bool) {
        guard loading == nil else { return }
        load(source, signedIn: signedIn)
    }

    func load(_ next: BackupSource, signedIn: Bool) {
        loading?.cancel()
        source = next
        clearFields()
        removeCopy()
        info = nil; error = nil; wrong = false
        replacing = localExists(storage: GroupStorage.shared)
        if signedIn { step = .cant(.signedIn); return }
        if case .file(let u) = next, u.pathExtension.lowercased() == "bbpass" { step = .cant(.passExport); return }
        step = cloud == nil ? .checking : .getting(nil)
        loading = Task { await read() }
    }

    private func read() async {
        do {
            let url: URL
            switch source {
            case .cloud(let file):
                url = try await BackupPlaces.current.fetch(file) { [weak self] part in
                    Task { @MainActor [weak self] in
                        if let self, case .getting = self.step { self.step = .getting(part) }
                    }
                }
            case .file(let picked):
                let dir = FileManager.default.temporaryDirectory.appendingPathComponent("open-backup-\(UUID().uuidString)", isDirectory: true)
                folder = dir
                url = try await Task.detached(priority: .userInitiated) { try Self.copyIn(picked, to: dir) }.value
            }
            guard !Task.isCancelled else { try? FileManager.default.removeItem(at: url); return }
            copy = url
            try Self.seal(url)
            step = .checking
            let peeked = try await Task.detached(priority: .userInitiated) { try localBackupPeekFile(path: url.path) }.value
            guard !Task.isCancelled else { return }
            info = Self.info(peeked)
            kind = wordsOnly ? .words : .password
            step = replacing ? .choose : .secret
        } catch {
            guard !Task.isCancelled else { return }
            if let p = error as? BackupProblem { step = .unreachable(p); return }
            switch Self.code(error) {
            case .tooNew: step = .tooNew
            case .ioFailed, .storeBusy: step = cloud == nil ? .cant(.unreadable) : .unreachable(nil)
            case .some: step = .cant(.damaged)
            case nil: step = cloud == nil ? .cant(.unreadable) : .unreachable(nil)
            }
        }
    }

    /// The copy brings its own attributes along: a locked file must still be removable, and no one reads it on a locked iPhone.
    nonisolated private static func seal(_ copy: URL) throws {
        try FileManager.default.setAttributes([.immutable: false], ofItemAtPath: copy.path)
        try FileManager.default.setAttributes([.protectionKey: FileProtectionType.complete], ofItemAtPath: copy.path)
    }

    /// A private copy of a picked file, which may be outside the sandbox or still in iCloud Drive.
    nonisolated private static func copyIn(_ file: URL, to dir: URL) throws -> URL {
        let fm = FileManager.default
        try fm.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.protectionKey: FileProtectionType.complete])
        let out = dir.appendingPathComponent(file.lastPathComponent)
        let scoped = file.startAccessingSecurityScopedResource()
        defer { if scoped { file.stopAccessingSecurityScopedResource() } }
        var refused: NSError?
        var copied = Result<Void, Error>.failure(CocoaError(.fileReadUnknown))
        NSFileCoordinator().coordinate(readingItemAt: file, options: .withoutChanges, error: &refused) { u in
            copied = Result { try fm.copyItem(at: u, to: out) }
        }
        if let refused { throw refused }
        try copied.get()
        return out
    }

    // MARK: the secret

    private var secret: BackupSecret { kind == .words ? .words(phrase) : .password(password) }

    /// Checks the secret against the file; nothing is written. A password goes straight on to the restore.
    func openBackup(app: AppModel) async {
        guard secretReady, !working, let copy else { return }
        working = true; error = nil; wrong = false
        let ffi: BackupSecretFfi = kind == .words ? .words(words: phrase) : .password(password: password)
        let path = copy.path
        do {
            let opened = try await Task.detached(priority: .userInitiated) { try localBackupCheckFile(path: path, secret: ffi) }.value
            working = false
            guard step == .secret, self.copy == copy else { return }
            info = Self.info(opened)
            usedWords = kind == .words
            if usedWords { step = .newPassword } else { await restore(app: app) }
        } catch {
            working = false
            failed(error)
        }
    }

    private func failed(_ e: Error) {
        switch Self.code(e) {
        case .wrongPassword, .wrongWords: wrong = true; step = .secret
        case .tooNew: step = .tooNew
        case .damaged, .notABackup, .emptyStore: step = .cant(.damaged)
        default: error = String(localized: "The backup could not be opened. Nothing was changed. Try again.")
        }
    }

    // MARK: restore

    func restore(app: AppModel) async {
        guard let copy, step != .restoring else { return }
        let from = step
        let secret = secret, password = vaultPassword
        step = .restoring; error = nil
        UIApplication.shared.isIdleTimerDisabled = true
        defer { UIApplication.shared.isIdleTimerDisabled = false }
        // No session may stay open on the replaced vault: it would write into the new one. The core lock alone leaves the
        // stage, so no lock screen comes up to ask for Face ID; `busy` refuses an unlock should an auto-lock bring one.
        app.busy = true
        if app.localUnlocked {
            let old = app.session, pending = app.pendingLock
            await Task.detached(priority: .userInitiated) { await pending?.value; old.lock() }.value
            lockOnClose = { [weak app] in
                if let app, app.localUnlocked, app.session === old { app.lock() }
            }
        }
        do {
            info = try await RestoreStore.restore(file: copy, secret: secret, newPassword: usedWords ? password : nil)
        } catch {
            app.busy = false
            step = from
            failed(error)
            return
        }
        app.busy = false
        lockOnClose = nil
        BackupEngine.shared.restored(from: cloud, fingerprint: info?.fingerprint)
        removeCopy()
        words = Array(repeating: "", count: 12); newAgain = ""
        if replacing {
            PendingAccount.clear()
            UpgradeModel.clearChoice()   // of a Turn on sync the replaced vault had not finished: never the restored vault's
            PasskeyIdentities.startClear()   // the replaced vault's passkeys; the new vault writes its own
        }
        if app.localUnlocked { app.lock() }   // drops the session locked above, with what it listed
        let alert = await app.localUnlockPassword(password)
        // Not open after all: the vault is restored, and the lock screen takes its password.
        if alert != nil || app.stage != .unlocked { close(); return }
        app.error = nil   // nothing the locked session ran into belongs on the done page
        step = .done
    }

    // MARK: out

    func clearFields() {
        password = ""; newPassword = ""; newAgain = ""
        words = Array(repeating: "", count: 12)
    }

    private func removeCopy() {
        if let copy { try? FileManager.default.removeItem(at: copy) }
        if let folder { try? FileManager.default.removeItem(at: folder) }
        copy = nil; folder = nil
    }

    /// Every way out of the flow.
    func close() {
        loading?.cancel()
        clearFields()
        removeCopy()
        lockOnClose?(); lockOnClose = nil
        OpenBackup.shared.source = nil
    }

    private static func code(_ e: Error) -> BackupError? {
        if let e = e as? BackupError { return e }
        if case PassFfiError.Failed(let message) = e { return BackupError(rawValue: message) }
        return nil
    }

    private static func info(_ i: BackupInfoFfi) -> BackupInfo {
        BackupInfo(createdMs: i.createdMs, storeId: i.storeId, vaults: i.vaults, items: i.items, attachments: i.attachments,
                   device: i.device, passwordOpens: i.passwordOpens)
    }
}

// MARK: - screens

/// From a chosen backup to an open vault (PI-B06..B08b).
struct OpenBackupView: View {
    @Environment(\.bbWidth) private var width
    @EnvironmentObject private var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var typeSize
    @StateObject private var flow: OpenFlow
    @ObservedObject private var backup = BackupEngine.shared
    @State private var reveal = false
    @State private var asking = false
    @State private var gate: IdentityRequest?
    @State private var exported: SettingsSharedFile?
    @State private var exportError: String?
    /// The vault is being written to a file: it may not be replaced now.
    @State private var exporting = false
    /// Still known when the share sheet is swiped away.
    @State private var exportedFile: URL?
    @State private var turnOn = false
    @State private var picking = false
    @FocusState private var passwordFocus: Bool
    @FocusState private var wordFocus: Int?
    @FocusState private var newFocus: Bool
    @FocusState private var againFocus: Bool
    /// The height of what `typed` holds.
    @State private var typedHeight: CGFloat = 0
    /// How much of a typing page shows: enough to keep the focused field in view when `typed` is taller than that.
    @State private var pageVisible: CGFloat = 0

    init(source: BackupSource) { _flow = StateObject(wrappedValue: OpenFlow(source: source)) }

    /// An account whose session ended stays on this iPhone behind the offline vault that was made beside it: that vault is
    /// the one in use, so a backup opens there. Not while the account itself is locked or open, also read-only.
    private var signedIn: Bool { app.store.hasAccount && !(app.store.sessionEnded && (app.localUnlocked || app.stage == .signedOut)) }

    var body: some View {
        screen
            .task { flow.start(signedIn: signedIn) }
            .identityGate($gate)
            .backupTurnOn($turnOn) { on in
                // Left at the words screen: asked and not turned on, as over an open vault (PI-B02).
                if !on { BackupEngine.shared.answer(false) }
                flow.close()
            }
            .sheet(item: $exported, onDismiss: { BackupExport.remove(exportedFile); exportedFile = nil }) { f in SettingsShareFile(url: f.url) { exported = nil } }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
                if case .success(let url) = result { flow.load(.file(url), signedIn: signedIn) }
            }
            // A lock ends the flow. The restore itself locks and unlocks, and is left to finish.
            .onChange(of: app.stage) { old, new in
                if old == .unlocked, new == .localLocked || new == .locked, flow.step != .restoring { flow.close() }
            }
    }

    @ViewBuilder private var screen: some View {
        switch flow.step {
        case .getting(let part): getting(part)
        case .checking: waiting(String(localized: "Checking the backup"))
        case .cant(let why): cant(why)
        case .tooNew: tooNew
        case .unreachable(let why): unreachable(why)
        case .choose: choose
        case .secret: secretScreen
        case .newPassword: newPassword
        case .restoring: restoring
        case .done: done
        }
    }

    // MARK: getting and checking

    private func getting(_ part: Double?) -> some View {
        ByWindow { gettingBlock(part) } phone: { gettingPhone(part) }
    }

    private func gettingBlock(_ part: Double?) -> some View {
        PassBlock(ground: t.bg, close: { flow.close() }, closeLabel: String(localized: "Cancel")) {
            gettingProgress(part).blockPart(.head).blockCentred()
            gettingTitle.blockPart(.head).blockCentred()
            backupRow.blockPart(.aside)
        }
    }

    private var gettingTitle: some View {
        ScreenTitle(title: String(localized: "Getting your backup from iCloud"), center: true)
    }

    @ViewBuilder private func gettingProgress(_ part: Double?) -> some View {
        if let part { ProgressView(value: part).tint(t.text).padding(.horizontal, 40) } else { ProgressView() }
    }

    private func gettingPhone(_ part: Double?) -> some View {
        outcome(title: String(localized: "Getting your backup from iCloud")) {
            if let part { ProgressView(value: part).tint(t.text).padding(.horizontal, 40) } else { ProgressView() }
        } extra: { backupRow } actions: { TextAction(title: String(localized: "Cancel"), id: "open-backup-close") { flow.close() } }
    }

    private func waiting(_ title: String) -> some View {
        ByWindow { waitingBlock(title) } phone: { waitingPhone(title) }
    }

    private func waitingBlock(_ title: String) -> some View {
        PassBlock(ground: t.bg, close: { flow.close() }, closeLabel: String(localized: "Cancel")) {
            ProgressView().blockPart(.head).blockCentred()
            ScreenTitle(title: title, center: true).blockPart(.head).blockCentred()
        }
    }

    private func waitingPhone(_ title: String) -> some View {
        outcome(title: title) { ProgressView() } extra: { EmptyView() } actions: {
            TextAction(title: String(localized: "Cancel"), id: "open-backup-close") { flow.close() }
        }
    }

    // MARK: PI-B06d, B06f

    private func cant(_ why: CantOpen) -> some View {
        ByWindow { cantBlock(why) } phone: { cantPhone(why) }
    }

    private func cantBlock(_ why: CantOpen) -> some View {
        let text = cantText(why), footer = cantFooter(why)
        return PassBlock(ground: t.bg, close: { flow.close() }, closeLabel: String(localized: "Cancel")) {
            tile("info.circle", t.red, t.redTint).blockPart(.head).blockCentred()
            ScreenTitle(title: String(localized: "This file can't be opened"), sub: text, center: true).blockPart(.head).blockCentred()
            VStack(alignment: .leading, spacing: 8) {
                cantRow
                Text(footer).font(.footnote).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .blockPart(.aside)
            if why != .signedIn {
                PrimaryButton(title: flow.cloud == nil ? String(localized: "Choose another file") : String(localized: "Choose another backup"),
                              id: "open-another") { if flow.cloud == nil { picking = true } else { flow.close() } }
            }
        }
    }

    private func cantPhone(_ why: CantOpen) -> some View {
        let text = cantText(why), footer = cantFooter(why)
        return outcome(title: String(localized: "This file can't be opened"), text: text) {
            tile("info.circle", t.red, t.redTint)
        } extra: {
            VStack(alignment: .leading, spacing: 8) {
                cantRow
                Text(footer).font(.footnote).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } actions: {
            if why != .signedIn {
                PrimaryButton(title: flow.cloud == nil ? String(localized: "Choose another file") : String(localized: "Choose another backup"),
                              id: "open-another") { if flow.cloud == nil { picking = true } else { flow.close() } }
            }
            TextAction(title: String(localized: "Cancel"), id: "open-backup-close") { flow.close() }
        }
    }

    @ViewBuilder private var cantRow: some View {
        if flow.cloud != nil { backupRow } else { badFileRow }
    }

    private func cantText(_ why: CantOpen) -> String {
        switch why {
        case .damaged: return String(localized: "It's damaged, or it isn't a Beebeeb Pass backup.")
        case .unreadable: return String(localized: "It couldn't be read.")
        case .passExport: return String(localized: "It's an exported Pass file, not a backup. Add what's in it with Import.")
        case .signedIn: return String(localized: "This \(BBDevice.word) is signed in to an account. A backup opens on an \(BBDevice.word) without one.")
        }
    }

    private func cantFooter(_ why: CantOpen) -> String {
        switch why {
        case .damaged: return String(localized: "Pass backups end in .bbpass-backup. Nothing was changed on this \(BBDevice.word).")
        case .unreadable, .signedIn: return String(localized: "Nothing was changed on this \(BBDevice.word).")
        case .passExport: return String(localized: "Import is in your vault. Nothing was changed on this \(BBDevice.word).")
        }
    }

    private var tooNew: some View {
        ByWindow { tooNewBlock } phone: { tooNewPhone }
    }

    private var tooNewBlock: some View {
        PassBlock(ground: t.bg, close: { flow.close() }, closeLabel: String(localized: "Not now")) {
            tile("arrow.clockwise", t.textSecondary, t.tile).blockPart(.head).blockCentred()
            ScreenTitle(title: String(localized: "Update Pass to open this backup"),
                        sub: String(localized: "It was made with a newer version of Pass."), center: true).blockPart(.head).blockCentred()
            VStack(alignment: .leading, spacing: 8) {
                backupRow
                (flow.cloud == nil ? Text("Nothing is wrong with the file.") : Text("Nothing is wrong with it. It stays in iCloud."))
                    .font(.footnote).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
            }
            .blockPart(.aside)
            PrimaryButton(title: String(localized: "Open the App Store"), id: "open-app-store") {
                if let u = URL(string: "https://apps.apple.com/app/id6840894007") { UIApplication.shared.open(u) }
            }
        }
    }

    private var tooNewPhone: some View {
        outcome(title: String(localized: "Update Pass to open this backup"),
                text: String(localized: "It was made with a newer version of Pass.")) {
            tile("arrow.clockwise", t.textSecondary, t.tile)
        } extra: {
            VStack(alignment: .leading, spacing: 8) {
                backupRow
                (flow.cloud == nil ? Text("Nothing is wrong with the file.") : Text("Nothing is wrong with it. It stays in iCloud."))
                    .font(.footnote).foregroundStyle(t.textTertiary).padding(.horizontal, 16)
            }
        } actions: {
            PrimaryButton(title: String(localized: "Open the App Store"), id: "open-app-store") {
                if let u = URL(string: "https://apps.apple.com/app/id6840894007") { UIApplication.shared.open(u) }
            }
            TextAction(title: String(localized: "Not now"), id: "open-backup-close") { flow.close() }
        }
    }

    private func unreachable(_ why: BackupProblem?) -> some View {
        ByWindow { unreachableBlock(why) } phone: { unreachablePhone(why) }
    }

    private func unreachableText(_ why: BackupProblem?) -> String {
        switch why {
        case .offline: return String(localized: "You're offline. Connect to the internet and try again.")
        case .signedOut: return String(localized: "iCloud is signed out or iCloud Drive is off. Turn it on in Settings.")
        default: return String(localized: "iCloud didn't give the file. Try again in a moment.")
        }
    }

    private func unreachableBlock(_ why: BackupProblem?) -> some View {
        PassBlock(ground: t.bg, close: { flow.close() }, closeLabel: String(localized: "Cancel")) {
            tile("icloud.slash", t.textSecondary, t.tile).blockPart(.head).blockCentred()
            ScreenTitle(title: String(localized: "Couldn't get this backup"), sub: unreachableText(why), center: true)
                .blockPart(.head).blockCentred()
            backupRow.blockPart(.aside)
            PrimaryButton(title: String(localized: "Try again"), id: "open-try-again") { flow.load(flow.source, signedIn: signedIn) }
        }
    }

    private func unreachablePhone(_ why: BackupProblem?) -> some View {
        outcome(title: String(localized: "Couldn't get this backup"), text: unreachableText(why)) {
            tile("icloud.slash", t.textSecondary, t.tile)
        } extra: { backupRow } actions: {
            PrimaryButton(title: String(localized: "Try again"), id: "open-try-again") { flow.load(flow.source, signedIn: signedIn) }
            TextAction(title: String(localized: "Cancel"), id: "open-backup-close") { flow.close() }
        }
    }

    // MARK: PI-B08, B08b

    private var vaultChanged: Date? {
        guard let dir = GroupStorage.shared.folder() else { return nil }
        let store = (dir as NSString).appendingPathComponent("store.json")
        return (try? FileManager.default.attributesOfItem(atPath: store))?[.modificationDate] as? Date
    }

    private var itemsHere: Int? { VaultIndex.shared.loaded ? VaultIndex.shared.all.count : nil }

    private var vaultLine: String {
        var parts: [String] = []
        if let d = vaultChanged {
            parts.append(Calendar.current.isDateInToday(d)
                ? String(localized: "Changed today, \(d.formatted(date: .omitted, time: .shortened))")
                : String(localized: "Changed \(BackupText.stamp(d))"))
        }
        if let n = itemsHere { parts.append(count(n)) }
        return parts.joined(separator: " · ")
    }

    private var choose: some View {
        ByWindow { chooseBlock } phone: { choosePhone }
            .overlay { if asking { replaceSheet } }
            .task { await backup.check() }
    }

    private var chooseTitle: some View {
        ScreenTitle(title: String(localized: "This \(BBDevice.word) already has a vault"),
                    sub: String(localized: "An \(BBDevice.word) holds one offline vault. Choose the one to keep."))
    }

    private var hereSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            phoneHeader("On this \(BBDevice.word) now")
            row("lock", String(localized: "Your vault"), vaultLine, plain: true)
        }
    }

    private var backupSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            phoneHeader("In the backup")
            backupRow
        }
    }

    private var chooseBlock: some View {
        PassBlock(ground: t.bg, back: (label: String(localized: "Settings"), go: { flow.close() })) {
            chooseTitle.blockPart(.head)
            hereSection.blockPart(.aside)
            backupSection.blockPart(.aside)
            PrimaryButton(title: String(localized: "Keep the vault on this \(BBDevice.word)"), id: "open-keep") { flow.close() }
            GlassButton(title: String(localized: "Replace it with the backup"), id: "open-replace") { exportError = nil; asking = true }
        }
    }

    private var choosePhone: some View {
        page(title: String(localized: "This \(BBDevice.word) already has a vault"),
             sub: String(localized: "An \(BBDevice.word) holds one offline vault. Choose the one to keep.")) {
            hereSection
            backupSection
        } actions: {
            PrimaryButton(title: String(localized: "Keep the vault on this \(BBDevice.word)"), id: "open-keep") { flow.close() }
            GlassButton(title: String(localized: "Replace it with the backup"), id: "open-replace") { exportError = nil; asking = true }
        }
        .localNav(back: String(localized: "Settings"), id: "open-backup-close") { flow.close() }
    }

    private var replaceText: String {
        let made = flow.info.map { Date(timeIntervalSince1970: Double($0.createdMs) / 1000) }
        let older = made.map { m in vaultChanged.map { m < $0 } ?? false } ?? false
        let here = itemsHere.map { String(localized: "The \($0) items on this \(BBDevice.word) are deleted") }
            ?? String(localized: "The items on this \(BBDevice.word) are deleted")
        let there: String
        if let n = flow.info?.items.map(Int.init) {
            there = older ? String(localized: "and \(n) older ones take their place.") : String(localized: "and the \(n) in the backup take their place.")
        } else {
            there = String(localized: "and the ones in the backup take their place.")
        }
        var out = here + " " + there
        if older, let made { out += " " + String(localized: "Anything you added or changed after \(BackupText.stamp(made)) is gone.") }
        switch backup.inCloud {
        case .current: out += " " + String(localized: "Its copies stay in iCloud and open with its 12 words.")
        case .outdated(let date): out += " " + BackupCopy.outdated(date)
        case .waiting: out += " " + BackupCopy.waiting
        case .nothing: out += " " + String(localized: "Beebeeb can't bring it back.")
        }
        return out
    }

    private var replaceSheet: some View {
        ZStack(alignment: .bottom) {
            Color.black.opacity(0.3).ignoresSafeArea().accessibilityHidden(true)
            ViewThatFits(in: .vertical) {
                replaceCard
                ScrollView { replaceCard }
            }
            .background(t.surface, in: RoundedRectangle(cornerRadius: 30))
            .overlay(RoundedRectangle(cornerRadius: 30).stroke(t.cardBorder, lineWidth: 0.5))
            .padding(.horizontal, 12).padding(.bottom, 8)
            .frame(maxWidth: width == .narrow ? nil : 560)
        }
        .accessibilityAddTraits(.isModal)
    }

    private var replaceCard: some View {
        VStack(alignment: .leading, spacing: Space.md) {
            Text("Replace your vault?").font(.title2.weight(.bold)).accessibilityAddTraits(.isHeader)
            Text(replaceText).font(.body).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            Button { export() } label: {
                HStack(spacing: 14) {
                    Image(systemName: "square.and.arrow.up").foregroundStyle(t.textSecondary).frame(width: 28).accessibilityHidden(true)
                    Text("Export my vault first").font(.body)
                    Spacer(minLength: 0)
                    if exporting { ProgressView() } else {
                        Image(systemName: "chevron.right").font(.footnote).foregroundStyle(t.textQuaternary).accessibilityHidden(true)
                    }
                }
                .padding(.horizontal, 16).padding(.vertical, 12).card(t).contentShape(Rectangle())
            }
            .buttonStyle(.plain).foregroundStyle(t.text).disabled(exporting).accessibilityIdentifier("open-export-first")
            ErrorLine(text: exportError)
            Text("Nothing is deleted until the backup opens.").font(.footnote).foregroundStyle(t.textTertiary)
            HStack(spacing: Space.md) {
                Button { asking = false } label: {
                    Text(String(localized: "Cancel")).font(.body.weight(.semibold)).foregroundStyle(t.text).multilineTextAlignment(.center)
                        .padding(.horizontal, 14).padding(.vertical, Space.sm).frame(maxWidth: .infinity, minHeight: 50)
                        .background(t.card, in: RoundedRectangle(cornerRadius: Radius.main))
                        .overlay(RoundedRectangle(cornerRadius: Radius.main).strokeBorder(t.separatorStrong, lineWidth: 1))
                        .contentShape(RoundedRectangle(cornerRadius: Radius.main))
                }
                .buttonStyle(.plain).accessibilityIdentifier("open-replace-cancel")
                Button { confirmReplace() } label: { Text("Replace") }
                    .buttonStyle(.mainDanger)
                    .accessibilityIdentifier("open-replace-confirm")
            }
            .disabled(exporting)
        }
        .padding(18)
    }

    private func export() {
        guard !exporting else { return }
        exporting = true; exportError = nil
        let app = app, s = app.session
        Task {
            do {
                let url = try await BackupExport.write()
                // A lock closed the flow in the meantime, also when a backup is open again by then: nobody is left to share it.
                // Every lock of an offline vault ends its session object.
                if app.session !== s || OpenBackup.shared.source == nil { BackupExport.remove(url) } else {
                    exportedFile = url
                    exported = SettingsSharedFile(url: url)
                }
            } catch { exportError = BackupExport.message(error) }
            exporting = false
        }
    }

    private func confirmReplace() {
        guard !exporting else { return }
        gate = .destructive("reauth-replace-vault", title: String(localized: "Replace your vault"),
                            reason: String(localized: "Replace the vault on this \(BBDevice.word)", comment: "Face ID prompt reason")) { _ in
            asking = false
            flow.step = .secret
        }
    }

    // MARK: PI-B06, B06b, B06c, B06e

    private func leaveSecret() {
        flow.clearFields(); flow.wrong = false; flow.error = nil
        if flow.replacing { flow.step = .choose } else { flow.close() }
    }

    private var secretScreen: some View {
        ByWindow { secretBlock } phone: { secretPhone }
    }

    private var secretBlock: some View {
        PassBlock(ground: t.bg, back: (label: String(localized: "Back"), go: { leaveSecret() })) {
            ScreenTitle(title: String(localized: "Open your backup"),
                        sub: flow.wordsOnly ? String(localized: "Type the 12 words you wrote down. Only they open an iCloud backup.") : nil)
                .blockPart(.head)
            backupRow.blockPart(.aside)
            if flow.wrong { phoneWrongBanner }
            if !flow.wordsOnly { kindPicker }
            if flow.kind == .words { phoneWordGrid } else { phonePasswordForm }
            wrongNote
            ErrorLine(text: flow.error)
            PrimaryButton(title: String(localized: "Open backup"), busy: flow.working, id: "open-backup", action: submit)
                .disabled(!flow.secretReady || flow.working)
        }
    }

    private var kindPicker: some View {
        Picker("Open with", selection: $flow.kind) {
            Text("Password").tag(SecretKind.password)
            Text("12 words").tag(SecretKind.words)
        }
        .pickerStyle(.segmented).accessibilityIdentifier("open-with")
        .onChange(of: flow.kind) { _, _ in flow.clearFields(); flow.wrong = false; flow.error = nil }
    }

    @ViewBuilder private var wrongNote: some View {
        if flow.wrong {
            (flow.wordsOnly ? Text("Without the 12 words, nobody can open this backup. Beebeeb can't either.")
                : Text("Without the password or the 12 words, nobody can open this backup. Beebeeb can't either."))
                .font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private var secretPhone: some View {
        page(title: String(localized: "Open your backup"),
             sub: flow.wordsOnly ? String(localized: "Type the 12 words you wrote down. Only they open an iCloud backup.") : nil,
             typing: passwordFocus || wordFocus != nil) {
            backupRow
            if flow.wrong { phoneWrongBanner }
            if !flow.wordsOnly { kindPicker }
            typed {
                if flow.kind == .words { phoneWordGrid } else { phonePasswordForm }
                wrongNote
                ErrorLine(text: flow.error)
            }
        } actions: {
            PrimaryButton(title: String(localized: "Open backup"), busy: flow.working, id: "open-backup", action: submit)
                .disabled(!flow.secretReady || flow.working)
        }
        .localNav(back: String(localized: "Back"), id: "open-backup-close") { leaveSecret() }
    }

    private func submit() {
        guard flow.secretReady else { return }
        passwordFocus = false; wordFocus = nil
        Task { await flow.openBackup(app: app) }
    }

    private var wrongTitle: String {
        flow.kind == .words ? String(localized: "These words don't open this backup") : String(localized: "That password doesn't open this backup")
    }

    private var wrongText: String {
        let made = flow.info.map { BackupText.day(Date(timeIntervalSince1970: Double($0.createdMs) / 1000)) } ?? ""
        return flow.kind == .words
            ? String(localized: "Check them against what you wrote down. It takes the words of the vault this backup was made from.")
            : String(localized: "Changed your password since? Use the one you had on \(made), or your 12 words.")
    }

    private var phonePasswordForm: some View {
        VStack(alignment: .leading, spacing: 6) {
            PhonePasswordBox(label: String(localized: "Password"), text: $flow.password, reveal: reveal, id: "open-password",
                             focus: $passwordFocus, onSubmit: submit) { eye }
            if !flow.wrong {
                Text("The password you had when this backup was made.").font(.footnote).foregroundStyle(t.textTertiary).padding(.leading, 4)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var eye: some View {
        Button { reveal.toggle() } label: {
            Image(systemName: reveal ? "eye.slash" : "eye").foregroundStyle(t.textTertiary)
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(reveal ? Text("Hide password") : Text("Show password"))
        .accessibilityIdentifier("open-password-reveal")
    }

    /// One word per box; a paste of several fills the boxes after it.
    private func spread(_ i: Int, _ v: String) {
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { flow.words[i] = parts[0]; wordFocus = i + 1; return }
        guard parts.count > 1 else { flow.words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { flow.words[i + k] = p }
        wordFocus = min(i + parts.count, 11)
    }

    /// After a miss, only a word that is not in the word list is marked.
    private func unknownWord(_ i: Int) -> Bool {
        guard flow.wrong else { return false }
        let w = flow.words[i]
        return !localWordSuggestions(prefix: w, limit: 8).contains(w)
    }

    private var phoneWrongBanner: some View {
        let words = flow.kind == .words
        return HStack(alignment: .top, spacing: 12) {
            Image(systemName: "info.circle").foregroundStyle(t.red).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(wrongTitle).font(.callout.weight(.semibold))
                Text(wrongText).font(.callout).foregroundStyle(t.textSecondary)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(14).background(t.red.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(words ? "alert-wrong-words" : "alert-wrong-password")
    }

    private func phoneBox(_ i: Int) -> some View {
        let focused = wordFocus == i, bad = unknownWord(i)
        return HStack(spacing: 8) {
            Text("\(i + 1)").font(.system(.caption, design: .monospaced)).foregroundStyle(t.textTertiary).fixedSize().frame(minWidth: 18, alignment: .trailing)
            TextField("", text: Binding(get: { flow.words[i] }, set: { spread(i, $0) }))
                .font(.system(.footnote, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(i == 11 ? .go : .next).focused($wordFocus, equals: i)
                .onSubmit { if i < 11 { wordFocus = i + 1 } else { submit() } }
                .accessibilityLabel(Text("Word \(i + 1)"))
                .accessibilityIdentifier("open-word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(minHeight: 38)
        .background(focused ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(bad ? t.errorOutline : focused ? t.accentDeep : t.cardBorder,
                                                                    lineWidth: bad || focused ? 1.5 : 0.5))
    }

    private var phoneWordGrid: some View {
        VStack(spacing: 8) {
            let cols = typeSize.isAccessibilitySize ? 1 : 3
            ForEach(0..<12 / cols, id: \.self) { r in
                HStack(spacing: 8) { ForEach(0..<cols, id: \.self) { c in phoneBox(r * cols + c) } }
            }
        }
    }

    // MARK: PI-B07a

    private var newPassword: some View {
        let c = localPasswordCheck(password: flow.newPassword)
        let valid = c.ok && flow.newPassword == flow.newAgain
        let set: () -> Void = { if valid { Task { await flow.restore(app: app) } } }
        return ByWindow { newPasswordBlock(c, valid: valid, set: set) } phone: { newPasswordPhone(c, valid: valid, set: set) }
    }

    private func newPasswordBlock(_ c: PasswordCheckFfi, valid: Bool, set: @escaping () -> Void) -> some View {
        ScrollViewReader { scroll in
        PassBlock(ground: t.bg, back: (label: String(localized: "Back"), go: { flow.clearFields(); flow.error = nil; flow.step = .secret })) {
            ScreenTitle(title: String(localized: "Choose a new password"),
                        sub: String(localized: "Your 12 words opened the backup. This password unlocks Pass on this \(BBDevice.word)."))
                .blockPart(.head)
            VStack(alignment: .leading, spacing: Space.sm) {
                PhonePasswordBox(label: String(localized: "New password"), text: $flow.newPassword, reveal: reveal, id: "open-new-password",
                                 focus: $newFocus) { eye }
                    .id("open-new-password")
                strength(minLength: Int(c.minLength), score: Int(c.score))
            }
            VStack(alignment: .leading, spacing: Space.sm) {
                PhonePasswordBox(label: String(localized: "Confirm password"), text: $flow.newAgain, reveal: reveal, id: "open-new-password-again",
                                 focus: $againFocus, onSubmit: set) { EmptyView() }
                    .id("open-new-password-again")
                if !flow.newAgain.isEmpty && flow.newPassword != flow.newAgain {
                    Text("The two passwords don't match.").font(.footnote).foregroundStyle(t.redText)
                }
            }.id("again")
            Text("Beebeeb can't reset it. If you forget it, only your 12 words open your vault.").font(.footnote)
                .foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            ErrorLine(text: flow.error)
            PrimaryButton(title: String(localized: "Set new password"), id: "open-set-password", action: set).disabled(!valid)
        }
        // The line under the field stays above the keyboard too.
        .onGeometryChange(for: CGFloat.self) { $0.size.height - $0.safeAreaInsets.bottom } action: { _ in if againFocus { Task { @MainActor in scroll.scrollTo("again") } } }
        .onChange(of: flow.newAgain) { Task { @MainActor in scroll.scrollTo("again") } }
        }
    }

    private func newPasswordPhone(_ c: PasswordCheckFfi, valid: Bool, set: @escaping () -> Void) -> some View {
        page(title: String(localized: "Choose a new password"),
             sub: String(localized: "Your 12 words opened the backup. This password unlocks Pass on this \(BBDevice.word)."),
             typing: newFocus || againFocus,
             focused: newFocus ? "open-new-password" : againFocus ? "open-new-password-again" : nil) {
            typed(spacing: Space.md, under: Space.md) {
                VStack(alignment: .leading, spacing: Space.sm) {
                    PhonePasswordBox(label: String(localized: "New password"), text: $flow.newPassword, reveal: reveal, id: "open-new-password",
                                     focus: $newFocus) { eye }
                        .id("open-new-password")
                    strength(minLength: Int(c.minLength), score: Int(c.score))
                }
                PhonePasswordBox(label: String(localized: "Confirm password"), text: $flow.newAgain, reveal: reveal, id: "open-new-password-again",
                                 focus: $againFocus, onSubmit: set) { EmptyView() }
                    .id("open-new-password-again")
                if !flow.newAgain.isEmpty && flow.newPassword != flow.newAgain {
                    Text("The two passwords don't match.").font(.footnote).foregroundStyle(t.redText)
                }
                Text("Beebeeb can't reset it. If you forget it, only your 12 words open your vault.").font(.footnote)
                    .foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                ErrorLine(text: flow.error)
            }
        } actions: {
            PrimaryButton(title: String(localized: "Set new password"), id: "open-set-password", action: set).disabled(!valid)
        }
        .localNav(back: String(localized: "Back"), id: "open-backup-close") {
            flow.clearFields(); flow.error = nil; flow.step = .secret
        }
    }

    /// The bars with their line beside them; with large text the line goes under them, or it would push the page off the screen.
    private func strength(minLength: Int, score: Int) -> some View {
        let n = flow.newPassword.count, short = n < minLength
        let lit = n == 0 ? 0 : short ? 1 : max(2, min(4, score))
        let color = short ? t.red : lit >= 3 ? t.green : t.accentDeep
        let bars = HStack(spacing: 6) {
            ForEach(1...4, id: \.self) { i in Capsule().fill(i <= lit ? color : t.cardBorder).frame(height: 3) }
        }
        let text = n == 0 ? "" : short ? "Needs at least \(minLength) characters, \(minLength - n) more."
                        : ["", "Weak.", "Okay.", "Good.", "Strong."][min(4, max(1, score))]
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { bars; Text(text).font(.footnote).foregroundStyle(t.textSecondary).fixedSize() }
            VStack(alignment: .leading, spacing: 8) { bars; Text(text).font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true) }
        }
        .accessibilityIdentifier("open-strength")
    }

    // MARK: PI-B07, B07b

    private var restoring: some View {
        ByWindow { restoringBlock } phone: { restoringPhone }
    }

    private var restoringBlock: some View {
        PassBlock(ground: t.bg) {
            Spinner().blockPart(.head).blockCentred()
            Text("Restoring your vault").font(.largeTitle.weight(.bold)).tracking(-0.8).multilineTextAlignment(.center)
                .blockPart(.head).blockCentred()
            Text(flow.info?.items.map { "\(count(Int($0))). " + String(localized: "Keep Pass open.") } ?? String(localized: "Keep Pass open."))
                .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .blockPart(.head).blockCentred()
            Text("The backup itself isn't changed.").font(.footnote.weight(.medium)).foregroundStyle(t.textTertiary)
                .multilineTextAlignment(.center).blockPart(.head).blockCentred()
        }
    }

    private var restoringPhone: some View {
        VStack(spacing: Space.md) {
            Spinner().padding(.bottom, Space.md)
            Text("Restoring your vault").font(.largeTitle.weight(.bold)).tracking(-0.8).multilineTextAlignment(.center)
            Text(flow.info?.items.map { "\(count(Int($0))). " + String(localized: "Keep Pass open.") } ?? String(localized: "Keep Pass open."))
                .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            Text("The backup itself isn't changed.").font(.footnote.weight(.medium)).foregroundStyle(t.textTertiary)
                .multilineTextAlignment(.center)
        }
        .padding(.horizontal, 20).padding(.top, 160).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(t.bg.ignoresSafeArea())
    }

    private var doneText: String {
        guard let i = flow.info else { return "" }
        let made = BackupText.stamp(Date(timeIntervalSince1970: Double(i.createdMs) / 1000))
        guard let n = i.items else { return String(localized: "As it was on \(made).") }
        return String(localized: "\(count(Int(n))), as they were on \(made).")
    }

    private var done: some View {
        ByWindow { doneBlock } phone: { donePhone }
    }

    private var doneBlock: some View {
        let face = app.biometryAvailable
        return PassBlock(ground: t.bg) {
            tile("checkmark", t.green, t.greenTint).blockPart(.head).blockCentred()
            ScreenTitle(title: String(localized: "Your vault is back"), sub: doneText, center: true)
                .blockPart(.head).blockCentred()
            VStack(alignment: .leading, spacing: 8) {
                doneCard(face: face)
                if face {
                    Text("\(Biometry.word) never moves to another \(BBDevice.word), so turn it on again here.").font(.footnote).foregroundStyle(t.textTertiary)
                        .padding(.horizontal, 16).fixedSize(horizontal: false, vertical: true)
                }
            }
            .blockPart(.aside)
            ErrorLine(text: app.error ?? flow.error).padding(.horizontal, 16)
            if face {
                PrimaryButton(title: String(localized: "Turn on \(Biometry.word)"), systemImage: Biometry.symbol, busy: flow.working, id: "open-faceid") {
                    Task { await finish(faceID: true) }
                }
                .disabled(flow.working)
                TextAction(title: String(localized: "Not now, I'll use my password"), id: "open-not-now") { Task { await finish(faceID: false) } }
                    .disabled(flow.working)
            } else {
                PrimaryButton(title: String(localized: "Open Pass"), id: "open-not-now") { Task { await finish(faceID: false) } }
            }
        }
    }

    private func doneCard(face: Bool) -> some View {
        VStack(spacing: 0) {
            if face {
                HStack(spacing: 14) {
                    Image(systemName: Biometry.symbol).foregroundStyle(t.textSecondary).frame(width: 28).accessibilityHidden(true)
                    Text("\(Biometry.word)")
                    Spacer()
                    Text("Off").foregroundStyle(t.textTertiary)
                }
                .padding(.horizontal, 16).frame(minHeight: 44).accessibilityElement(children: .combine)
                Divider().padding(.leading, 58)
            }
            HStack(spacing: 14) {
                Image(systemName: "cloud").foregroundStyle(t.textSecondary).frame(width: 28).accessibilityHidden(true)
                Toggle("Back up to iCloud", isOn: $flow.backUp).accessibilityIdentifier("open-back-up")
            }
            .padding(.horizontal, 16).frame(minHeight: 44)
        }
        .card(t)
    }

    private var donePhone: some View {
        let face = app.biometryAvailable
        return outcome(title: String(localized: "Your vault is back"), text: doneText) {
            tile("checkmark", t.green, t.greenTint)
        } extra: {
            VStack(alignment: .leading, spacing: 8) {
                doneCard(face: face)
                if face {
                    Text("\(Biometry.word) never moves to another \(BBDevice.word), so turn it on again here.").font(.footnote).foregroundStyle(t.textTertiary)
                        .padding(.horizontal, 16).fixedSize(horizontal: false, vertical: true)
                }
                ErrorLine(text: app.error ?? flow.error).padding(.horizontal, 16)
            }
        } actions: {
            if face {
                PrimaryButton(title: String(localized: "Turn on \(Biometry.word)"), systemImage: Biometry.symbol, busy: flow.working, id: "open-faceid") {
                    Task { await finish(faceID: true) }
                }
                .disabled(flow.working)
                TextAction(title: String(localized: "Not now, I'll use my password"), id: "open-not-now") { Task { await finish(faceID: false) } }
                    .disabled(flow.working)
            } else {
                PrimaryButton(title: String(localized: "Open Pass"), id: "open-not-now") { Task { await finish(faceID: false) } }
            }
        }
    }

    /// Face ID, then the backup as the toggle says, then the vault.
    private func finish(faceID: Bool) async {
        guard !flow.working else { return }
        app.error = nil
        if faceID, !app.localFaceIdOn() {
            flow.working = true
            let ok = await app.localSetFaceID(on: true, password: flow.vaultPassword)
            flow.working = false
            guard ok else { return }
        }
        guard flow.backUp else { BackupEngine.shared.answer(false); flow.close(); return }
        // The words were typed a moment ago, so they count as saved. After a password they are shown first.
        if flow.usedWords, !BackupTurnOn.wordsJustConfirmed(app) { return }
        turnOn = true
    }

    // MARK: layout

    private static let typedID = "open-typed"

    /// The fields of a page and all that is under them: `page` keeps this free of the button while typing.
    private func typed<C: View>(spacing: CGFloat = Space.lg, under: CGFloat = 12, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: spacing) { content() }
            .padding(.bottom, under)
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { typedHeight = $0 }
            .id(Self.typedID)
    }

    /// `typing`: a field has the keyboard. iOS brings only that field into view, so the page scrolls on to the end of `typed`
    /// when that fits; with very large text it does not, and `focused` (the id of the field with the keyboard) is scrolled to.
    private func page<C: View, A: View>(title: String, sub: String? = nil, typing: Bool = false, focused: String? = nil,
                                        @ViewBuilder content: () -> C, @ViewBuilder actions: () -> A) -> some View {
        let fields = content()
        return ScrollViewReader { scroll in
            ScrollView {
                VStack(alignment: .leading, spacing: Space.lg) {
                    ScreenTitle(title: title, sub: sub)
                    fields
                }
                .padding(.horizontal, 20).padding(.bottom, 12)
            }
            .onScrollGeometryChange(for: PageRoom.self, of: {
                PageRoom(visible: $0.containerSize.height - $0.contentInsets.top - $0.contentInsets.bottom, content: $0.contentSize.height)
            }) { old, new in
                pageVisible = new.visible
                guard typing, new.hidden > 0 else { return }
                if let focused, typedHeight > new.visible {
                    withAnimation { scroll.scrollTo(focused, anchor: .center) }
                } else if new.hidden > old.hidden, typedHeight <= new.visible {
                    withAnimation { scroll.scrollTo(Self.typedID, anchor: .bottom) }
                }
            }
            .onChange(of: focused) { _, id in
                guard typing, let id, pageVisible > 0, typedHeight > pageVisible else { return }
                withAnimation { scroll.scrollTo(id, anchor: .center) }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .scrollBounceBehavior(.basedOnSize)
        .background(t.bg.ignoresSafeArea())
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) { actions() }.padding(.horizontal, 20).padding(.bottom, 12)
        }
    }

    /// The centred pages: a mark, a title, a line, then what it is about; the actions at the bottom.
    private func outcome<M: View, E: View, A: View>(title: String, text: String? = nil, @ViewBuilder mark: () -> M,
                                                    @ViewBuilder extra: () -> E, @ViewBuilder actions: () -> A) -> some View {
        ScrollView {
            VStack(spacing: Space.lg) {
                mark()
                ScreenTitle(title: title, sub: text, center: true)
                extra()
            }
            .padding(.horizontal, 20).padding(.top, 60).padding(.bottom, 12)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(t.bg.ignoresSafeArea())
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) { actions() }.padding(.horizontal, 20).padding(.bottom, 12)
        }
    }

    private func tile(_ icon: String, _ tint: Color, _ fill: Color) -> some View {
        Image(systemName: icon).font(.system(size: 32)).foregroundStyle(tint)
            .frame(width: 72, height: 72).background(fill, in: RoundedRectangle(cornerRadius: 20))
            .accessibilityHidden(true)
    }

    private func phoneHeader(_ title: LocalizedStringKey) -> some View {
        Text(title).textCase(.uppercase).font(.footnote).foregroundStyle(t.textTertiary).padding(.leading, 16)
    }

    private func row(_ icon: String, _ title: String, _ sub: String, plain: Bool = false) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon).foregroundStyle(t.textSecondary)
                .frame(width: 30, height: 30)
                .background(plain ? Color.clear : t.tile, in: RoundedRectangle(cornerRadius: 7))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.body).lineLimit(2).truncationMode(.middle)
                if !sub.isEmpty { Text(sub).font(.callout).foregroundStyle(t.textTertiary) }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16).padding(.vertical, 10).card(t)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var backupRow: some View {
        if let f = flow.cloud {
            let date = BackupText.when(Date(timeIntervalSince1970: Double(flow.info?.createdMs ?? f.ms) / 1000))
            row("iphone", flow.info?.device ?? f.info?.device ?? String(localized: "iCloud backup"),
                date + " · " + BackupText.size(f.bytes))
                .accessibilityIdentifier("open-backup-row")
        } else if case .file(let url) = flow.source {
            row("doc", url.lastPathComponent, fileLine(url)).accessibilityIdentifier("open-backup-row")
        }
    }

    private func fileLine(_ url: URL) -> String {
        guard let i = flow.info else { return size(url) ?? "" }
        let date = BackupText.when(Date(timeIntervalSince1970: Double(i.createdMs) / 1000))
        return date + (i.items.map { " · " + count(Int($0)) } ?? "")
    }

    @ViewBuilder private var badFileRow: some View {
        if case .file(let url) = flow.source {
            let parent = url.deletingLastPathComponent()
            let folder = (try? parent.resourceValues(forKeys: [.localizedNameKey]))?.localizedName ?? parent.lastPathComponent
            let place = parent.lastPathComponent == "File Provider Storage" ? nil : String(localized: "in \(folder)")
            row("doc", url.lastPathComponent, [size(url), place].compactMap { $0 }.joined(separator: " · "))
                .accessibilityIdentifier("open-backup-row")
        }
    }

    private func size(_ url: URL) -> String? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let n = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize else { return nil }
        return BackupText.size(Int64(n))
    }

    private func count(_ n: Int) -> String { n == 1 ? String(localized: "1 item") : String(localized: "\(n) items") }
}

/// How much of a page shows between the top bar and the button, and how tall the page is.
private struct PageRoom: Equatable {
    let visible: CGFloat
    let content: CGFloat
    var hidden: CGFloat { content - visible }
}

/// `BBField` for a password, and with the keyboard as drawn (PI-B06, PI-B07a): the card colour, an amber line and a soft
/// ring outside it, as sign-up has.
private struct PhonePasswordBox<Trailing: View>: View {
    @Environment(\.theme) private var t
    let label: String
    @Binding var text: String
    let reveal: Bool
    let id: String
    let focus: FocusState<Bool>.Binding
    var onSubmit: () -> Void = {}
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        let on = focus.wrappedValue, halo: CGFloat = 3.5
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.footnote.weight(.medium)).foregroundStyle(t.textSecondary).padding(.leading, 4)
                .accessibilityIdentifier("\(id)-label")
            HStack(spacing: 10) {
                Image(systemName: "lock").foregroundStyle(t.textTertiary).frame(width: 18).accessibilityHidden(true)
                Group {
                    if reveal { TextField("", text: $text) } else { SecureField("", text: $text) }
                }
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .focused(focus)
                .accessibilityLabel(label)
                .accessibilityIdentifier(id)
                .submitLabel(.go).onSubmit(onSubmit)
                trailing()
            }
            .font(.body).tint(t.accentDeep)
            .padding(.horizontal, 14).frame(minHeight: 46)
            .background(on ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(on ? t.accentDeep : t.cardBorder, lineWidth: on ? 1 : 0.5)
                .allowsHitTesting(false))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl + halo).strokeBorder(on ? t.accent.opacity(0.3) : .clear, lineWidth: halo)
                .padding(-halo).allowsHitTesting(false))
        }
    }
}

/// PI-B07's ring. The restore reports no progress, so it turns.
private struct Spinner: View {
    @Environment(\.theme) private var t
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var turning = false
    var body: some View {
        ZStack {
            Circle().stroke(t.cardBorder, lineWidth: 4)
            Circle().trim(from: 0, to: 0.62).stroke(t.text, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                .rotationEffect(.degrees(turning ? 270 : -90))
        }
        .frame(width: 60, height: 60)
        .onAppear { if !still { withAnimation(.linear(duration: 1).repeatForever(autoreverses: false)) { turning = true } } }
        .accessibilityHidden(true)
    }
}
