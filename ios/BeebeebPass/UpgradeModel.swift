import Foundation
import SwiftUI
import BeebeebAccountKit

enum UpgradeStep: Equatable { case intro, signIn, secondFactor, prove, createEmail, createVerify, createTerms, createPassword, preview, choose, duplicates, progress, done, failed, words, faceId }

enum UpgradeChoice: Equatable { case separate, merge(String) }

private final class ProgressBridge: ProgressSink, @unchecked Sendable {
    let report: @Sendable (UInt64, UInt64) -> Void
    init(_ report: @escaping @Sendable (UInt64, UInt64) -> Void) { self.report = report }
    func onProgress(done: UInt64, total: UInt64) { report(done, total) }
}

/// "Turn on sync": sign in on the offline vault's own session, prove the account key, preview, choose, copy, verify, finalize.
/// The session is the app's local PassSession; after `upgradeFinalize` it is the account session and the account master
/// is sealed into the KeyStore as at sign-in.
@MainActor
final class UpgradeModel: ObservableObject {
    @Published var step: UpgradeStep = .intro
    @Published var busy = false
    @Published var error: String?
    @Published var wrongPhrase = false
    @Published var plan: UpgradePlanFfi?
    @Published var choice: UpgradeChoice?
    @Published var rule: DuplicateRuleFfi?
    @Published var done: UInt64 = 0
    @Published var total: UInt64 = 0
    @Published var report: VerifyReportFfi?
    @Published var email = ""
    /// Finish setup for an existing account: the sign-in step opens with this email.
    var prefillEmail = ""
    @Published var codeLength = 8
    @Published var minPassword = 12
    @Published var resent = false
    /// True on the create-account path: the vault's own master key is used, so there is no prove step.
    @Published var creating = false
    /// Sync was refused with pass_not_enabled: the failed step shows the paywall instead of the dead end.
    @Published var needsPlan = false
    /// First-run "Create a Beebeeb account" (pass-ios-launch 117): no vault yet. The password step makes the vault with that
    /// one password and creates the account on its key at once; then the words, the Face ID offer, the paywall, the vault.
    private(set) var fresh = false
    /// Fresh path: this model made the vault on this iPhone (only such a vault is ever erased, and only before the account exists).
    private(set) var localMade = false
    /// Fresh path: the Face ID offer was answered (on = carried into the account seal when that runs after the paywall).
    private(set) var faceDone = false
    private var faceWanted = false
    let resuming: Bool
    /// Opened by a refused write on a signed-in account (not by Turn on sync): a purchase just closes the paywall.
    var refusedWrite = false
    private var signUp: PassSignUp?
    private var emailCode = ""
    private var generatedPassword = false

    private unowned let app: AppModel
    private var session: PassSession
    private var password = ""
    private var finalized = false
    private var sealed = false
    private var accountMade = false
    private var needsUpload = false
    private var touched = false   // sign_in locks the session's local vault; cancel then re-locks the app
    private nonisolated static let saved = "upgrade-choice"   // "separate" | "merge:<id>" | "…|newer"
    /// The Keep/Merge choice survives a lost UserDefaults: it is also written next to the offline vault (Application Support).
    private nonisolated static var choiceFile: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("upgrade-choice.txt")
    }
    nonisolated static func saveChoice(_ tag: String, defaults: UserDefaults = .standard, file: URL? = nil) {
        defaults.set(tag, forKey: saved)
        let f = file ?? choiceFile
        try? FileManager.default.createDirectory(at: f.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? tag.write(to: f, atomically: true, encoding: .utf8)
    }
    nonisolated static func savedChoice(defaults: UserDefaults = .standard, file: URL? = nil) -> String? {
        defaults.string(forKey: saved) ?? (try? String(contentsOf: file ?? choiceFile, encoding: .utf8))
    }
    nonisolated static func clearChoice(defaults: UserDefaults = .standard, file: URL? = nil) {
        defaults.removeObject(forKey: saved)
        try? FileManager.default.removeItem(at: file ?? choiceFile)
        clearResumeNote(defaults: defaults, file: noteFile(beside: file))
    }

    // MARK: resume note

    /// What the resume screen (PI-O17) names: the account email and the items done / total of an unfinished upload.
    /// Kept beside the choice (UserDefaults + Application Support) and cleared with it. Never a password, word or key.
    struct ResumeNote: Equatable { let email: String; let done: UInt64; let total: UInt64 }
    private nonisolated static let note = "upgrade-resume-note"   // "<email>\n<done>\n<total>"
    private nonisolated static func noteFile(beside choice: URL? = nil) -> URL {
        (choice ?? choiceFile).deletingLastPathComponent().appendingPathComponent("upgrade-resume-note.txt")
    }
    nonisolated static func saveResumeNote(_ n: ResumeNote, defaults: UserDefaults = .standard, file: URL? = nil) {
        guard !n.email.isEmpty, n.total > 0 else { return }
        let text = "\(n.email)\n\(min(n.done, n.total))\n\(n.total)"
        defaults.set(text, forKey: note)
        let f = file ?? noteFile()
        try? FileManager.default.createDirectory(at: f.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? text.write(to: f, atomically: true, encoding: .utf8)
    }
    nonisolated static func resumeNote(defaults: UserDefaults = .standard, file: URL? = nil) -> ResumeNote? {
        guard let text = defaults.string(forKey: note) ?? (try? String(contentsOf: file ?? noteFile(), encoding: .utf8)) else { return nil }
        let p = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        guard p.count == 3, !p[0].isEmpty, let d = UInt64(p[1]), let t = UInt64(p[2]), t > 0, d <= t else { return nil }
        return ResumeNote(email: p[0], done: d, total: t)
    }
    nonisolated static func clearResumeNote(defaults: UserDefaults = .standard, file: URL? = nil) {
        defaults.removeObject(forKey: note)
        try? FileManager.default.removeItem(at: file ?? noteFile())
    }
    /// Cancel aborts the journal only before a verified run (the crate refuses a verified one) and never after finalize.
    nonisolated static func shouldAbortOnCancel(touched: Bool, finalized: Bool, verified: Bool) -> Bool { touched && !finalized && !verified }

    init(app: AppModel, resuming: Bool = false) {
        self.app = app; self.session = app.session; self.resuming = resuming
    }

    // MARK: derived

    var localItems: Int { Int(plan?.vaults.reduce(0) { $0 + $1.items } ?? 0) }
    var hasAccountVaults: Bool { !(plan?.accountVaults.isEmpty ?? true) }
    var canCancel: Bool { step != .progress && step != .done }
    /// The item count the done step names: the verified run's, or the preview's on the create path.
    var itemsUploaded: Int { report.map { Int($0.itemsOk) } ?? localItems }
    /// The run's `total` counts steps: one per new vault (Keep separate), one per item, one per attachment. The
    /// progress line counts items, so the vault steps (they come first) are taken off: 5 items read "of 5", not "of 6".
    private var vaultSteps: UInt64 { choice == .separate ? UInt64(plan?.vaults.count ?? 0) : 0 }
    var itemsTotal: UInt64 { localItems > 0 ? UInt64(localItems) : (total > vaultSteps ? total - vaultSteps : total) }
    var itemsDone: UInt64 { min(itemsTotal, done > vaultSteps ? done - vaultSteps : 0) }

    private func fail(_ e: Error) {
        error = Self.calm(e)
        if "\(e)".contains("pass_not_enabled") { needsPlan = true; error = nil; step = .failed }
        #if DEBUG
        // Kind and HTTP status only; never the message itself (it can carry a word, key or token).
        let raw = "\(e)"
        let http = raw.range(of: #"\b[1-5][0-9]{2}\b"#, options: .regularExpression).map { String(raw[$0]) } ?? "none"
        NSLog("bb-upgrade-fail step=%@ kind=%@ http=%@", String(describing: step), String(raw.prefix { $0 != "(" }), http)
        #endif
    }

    /// Calm copy for every raw code the upgrade calls can return; no code text is ever shown.
    nonisolated static func calm(_ e: Error) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        case PassFfiError.Conflict: raw = "conflict"
        default: raw = "\(e)"
        }
        return calm(code: raw) ?? AppModel.message(e)
    }

    nonisolated static func calm(code raw: String) -> String? {
        let table: [(String, String)] = [
            ("needs_account", "Sign-in for sync isn't available yet. Your local vault is untouched."),
            ("not_local", "This vault is already using an account."),
            ("not_proven", "Confirm your master key first, then try again."),
            ("wrong_key", "That master key doesn't match this account."),
            ("verify_failed", "The copy didn't check out. Nothing was removed. Try again."),
            ("sign_in_required", "Your sign-in ended. Sign in again to continue."),
            ("no_session_token", "Your sign-in ended. Sign in again to continue."),
            ("locked", "Unlock your vault and try again."),
            ("unauthorized", "Your sign-in ended. Sign in again to continue."),
            ("pass_not_enabled", AppModel.syncNeedsPlanCopy),
            ("key_binding_missing", "Sign in with your password once on this device, then try again."),
            ("quota", "Your account is out of storage. Free some space and try again."),
            ("account_vault_empty", "That vault has nothing to merge into. Choose Separate instead."),
        ]
        for (k, v) in table where raw.contains(k) { return v }
        let l = raw.lowercased()
        if l.contains("500") || l.contains("502") || l.contains("503") || l.contains("server") {
            return "Beebeeb couldn't be reached right now. Try again in a moment."
        }
        return nil
    }

    private func work<T>(_ body: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: body).value }
        catch { fail(error); return nil }
    }

    // MARK: steps

    func start() { error = nil; step = .signIn }

    // MARK: create an account on the local vault (PI-A31..A37 content, then PI-O13 / O16)

    func startCreate() { error = nil; creating = true; step = .createEmail }

    /// The first-run path (the Welcome or sign-in screen's "Create a Beebeeb account"): no vault exists yet.
    func startFresh() { error = nil; fresh = true; creating = true; step = .createEmail }

    /// Steps the create bar counts: the package's sign-up counts Email, Verify, Terms, Password "of 5"; the fresh path's
    /// master key (and the Face ID offer with it) is the fifth.
    var stepTotal: Int { 5 }

    /// Back on the email step: the intro of Turn on sync, or the first screen on the fresh path (nothing was made yet).
    func backFromEmail() {
        error = nil
        if fresh { app.cancelSignUp(); return }
        creating = false; step = .intro
    }

    /// What follows a failed account creation on the fresh path. Signed in = the account exists (only the upload failed;
    /// for want of a plan the words and the Face ID offer still come before the paywall).
    nonisolated static func freshAfterFailure(needsPlan: Bool, signedIn: Bool, wrongCode: Bool, faceDone: Bool) -> UpgradeStep {
        if signedIn { return needsPlan && !faceDone ? .words : .failed }
        return wrongCode ? .createVerify : .createPassword
    }

    /// The vault made for a fresh sign-up is erased only while no account holds it (the next try makes a new one with the
    /// password then typed, so the vault and the account never get two passwords). Never a vault this model did not make.
    nonisolated static func shouldDropFreshVault(fresh: Bool, localMade: Bool, signedIn: Bool) -> Bool { fresh && localMade && !signedIn }

    /// Fresh path: the words were shown and the saved tick set.
    func wordsSaved() { error = nil; app.localWords = []; step = .faceId }

    /// Fresh path: the Face ID offer was answered. On a sealed account it is turned on now; before the seal (the plan comes
    /// first) it is turned on for the vault and carried into the account seal. Then the paywall when sync was refused for
    /// want of a plan, else the vault.
    func faceChosen(_ on: Bool) async {
        error = nil
        if on {
            if sealed {
                if !generatedPassword { await app.enableFaceID() }
            } else if localMade, !password.isEmpty {
                _ = await app.localSetFaceID(on: true, password: password)
            }
            if let e = app.error { error = e; app.error = nil; return }
        }
        faceWanted = on; faceDone = true
        if needsPlan { step = .failed } else if sealed { await app.finishUpgrade() } else { await retry() }
    }

    /// Fresh path, "Not now" on the paywall or the failed step: the account exists, sync waits for a plan. The vault on this
    /// iPhone opens offline (its entry holds the words and the account); Settings > Turn on sync signs in to it later.
    func leaveFresh() async {
        if finalized { await app.finishUpgrade(); return }
        if localMade { password = ""; await app.localOpenVault(); return }
        app.cancelSignUp()
    }

    // MARK: the package's sign-up screens (PassAuthBackend; PI-L02..L05)

    /// Where the flow goes once the package's password step is done, when the account was made and the upload failed.
    private var kitNext: UpgradeStep?

    /// Like `work`, but throws (the package's screen shows the message) and never changes the step.
    private func kitWork<T>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: body).value }
        catch {
            if "\(error)".contains("pass_not_enabled") { needsPlan = true }
            throw error
        }
    }

    /// Asks for the email code; returns its length and the password minimum. The code is only checked by
    /// `createAccount`, with the password.
    func kitSendCode(_ address: String) async throws -> (Int, Int) {
        let f = app.appFetch
        let e = address.trimmingCharacters(in: .whitespaces)
        let su: PassSignUp
        do { su = try await kitWork { try signUpStart(fetch: f, email: e) } } catch { throw PassAuthBackend.kitError(error) }
        signUp = su; email = e; emailCode = ""
        codeLength = Int((try? su.codeLength()) ?? 8)
        minPassword = Int((try? su.minLength()) ?? 12)
        resent = false
        step = .createVerify
        return (codeLength, minPassword)
    }

    func kitResend() async throws {
        guard let su = signUp else { throw AccountKitError(code: "failed") }
        do { try await kitWork { try su.resendCode() } } catch { throw PassAuthBackend.kitError(error) }
        resent = true
    }

    /// The code is kept for `createAccount`; a new code after a refused one clears the line the host showed for it.
    func kitCodeEntered(_ code: String) {
        emailCode = code.trimmingCharacters(in: .whitespaces); error = nil
        step = .createTerms
    }

    func kitTermsAccepted() { error = nil; step = .createPassword }

    /// The password step. Fresh path: the vault is made with this one password and the account at once on its key (a
    /// failure before the account exists throws for the screen and erases that vault). Turn on sync: the local vault's
    /// counts are read for the preview. `kitPasswordChosen` and `kitCreated` follow when this returns.
    func kitSetPassword(_ pw: String) async throws {
        password = pw; kitNext = nil
        do {
            if fresh { try await kitCreateFresh(); return }
            let s = session
            plan = try await kitWork { try Self.localPlan(s) }
        } catch {
            throw PassAuthBackend.kitError(error)
        }
    }

    /// True only when the password is the one the package made, unedited: the account then unlocks with Face ID or the
    /// passcode (`AppModel.sealPlan`), as nobody knows that password.
    func kitPasswordChosen(generated: Bool) { generatedPassword = generated }

    /// The package's flow ended: the preview (Turn on sync), or the upload and seal (fresh path), or where a failed upload
    /// of a made account goes on.
    func kitCreated() {
        if let next = kitNext { kitNext = nil; step = next; return }   // keeps the failed step's line
        error = nil
        if fresh { Task { await createRun() } } else { step = .preview }
    }

    private func kitCreateFresh() async throws {
        let pw = password, f = app.appFetch
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        if !localMade {
            let made = try await kitWork { () -> (PassSession, String) in
                let c = try LocalCreate.begin()
                let words = try c.words()
                try c.acknowledgeSaved()   // the words are shown on the step right after the account exists
                let s = try c.finish(storage: GroupStorage.shared, fetch: f, password: pw, nowMs: now)
                return (s, words)
            }
            session = made.0; localMade = true
            app.adoptFreshVault(made.0, words: made.1)
        }
        let s = session, em = email, code = emailCode, base = AppModel.apiBase
        touched = true
        if !accountMade && s.isSignedIn() { accountMade = true; needsUpload = true }
        guard !accountMade else { return }
        do {
            try await kitWork { try s.createAccount(email: em, password: pw, emailCode: code, apiBase: base) }
            accountMade = true
        } catch {
            let signedIn = s.isSignedIn()
            if signedIn {
                // The account exists (only the upload failed): the flow goes on, to the words before a paywall, or the failed step.
                accountMade = true; needsUpload = true
                kitNext = Self.freshAfterFailure(needsPlan: needsPlan, signedIn: true, wrongCode: false, faceDone: faceDone)
                if kitNext == .failed { self.error = Self.calm(error) }
                return
            }
            if Self.shouldDropFreshVault(fresh: fresh, localMade: localMade, signedIn: signedIn) {
                localMade = false
                await app.dropFreshVault()
            }
            // A refused code shows nothing on the password step of the package's flow: the line above it says so.
            if PassAuthBackend.kitError(error).code == "invalid_code" { self.error = AppModel.message(error) }
            throw error
        }
    }

    /// What the local vaults hold, in the shape of the upgrade plan (no account vaults, no duplicates).
    nonisolated static func localPlan(_ s: PassSession) throws -> UpgradePlanFfi {
        var out: [PlanVaultFfi] = []
        for v in try Decode.vaults(try s.listVaults()) {
            let items = try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id).filter { $0.item.type != "account" }
            out.append(PlanVaultFfi(id: v.id, name: v.name, items: UInt64(items.count),
                                    passkeys: UInt64(items.reduce(0) { $0 + $1.item.passkeys.count }),
                                    totp: UInt64(items.filter { $0.item.totp != nil }.count),
                                    attachments: 0, attachmentBytes: 0, historyDropped: 0))
        }
        return UpgradePlanFfi(vaults: out, accountVaults: [], sameRoot: true, duplicates: [])
    }

    /// Creates the account on this iPhone's own key (c2), uploads and verifies, then finalizes and seals as at sign-in.
    func createRun() async {
        let s = session, em = email, pw = password, code = emailCode, base = AppModel.apiBase
        let keep = generatedPassword
        done = 0; total = 0; step = .progress; error = nil
        touched = true
        // A first try may have made the account and then failed in the upload: the session is signed in then, so
        // Try again resumes at the upload and never asks for the account a second time.
        if !accountMade && s.isSignedIn() { accountMade = true; needsUpload = true }
        if !accountMade {
            let ok: Bool? = await work({
                if keep { try s.createAccountGenerated(email: em, password: pw, emailCode: code, apiBase: base) }
                else { try s.createAccount(email: em, password: pw, emailCode: code, apiBase: base) }
                return true
            })
            guard ok != nil else {
                let wrongCode = error == String(localized: "That code is wrong or expired. Check it or ask for a new one.")
                if fresh {
                    let signedIn = s.isSignedIn()
                    if signedIn { accountMade = true; needsUpload = true }
                    if Self.shouldDropFreshVault(fresh: fresh, localMade: localMade, signedIn: signedIn) {
                        localMade = false
                        await app.dropFreshVault()
                    }
                    step = Self.freshAfterFailure(needsPlan: needsPlan, signedIn: signedIn, wrongCode: wrongCode, faceDone: faceDone)
                    return
                }
                // A wrong or expired code goes back to its step; anything else stays on the failed screen.
                if wrongCode { step = .createVerify } else { step = .failed }
                return
            }
            accountMade = true
        }
        if needsUpload {
            let bridge = ProgressBridge { [weak self] d, t in Task { @MainActor in self?.done = d; self?.total = t } }
            guard let rep = await work({ try s.upgradeRun(target: .separate, rule: .keepBoth, progress: bridge) }) else { step = .failed; return }
            report = rep; needsUpload = false
        }
        await finalize()
    }

    func signIn(email: String, password pw: String) async {
        let s = session
        touched = true
        guard let r = await work({ try s.upgradeSignIn(email: email, password: pw) }) else { return }
        self.email = email; password = pw
        step = (r == .secondFactor) ? .secondFactor : .prove
    }

    func verifySecondFactor(_ code: String) async {
        let s = session
        guard await work({ try s.upgradeVerifySecondFactor(code: code) }) != nil else { return }
        step = .prove
    }

    /// `phrase` nil proves with this vault's own phrase; a typed phrase proves the account's. A miss shows the wrong-phrase state.
    func prove(phrase: String?) async {
        let s = session
        wrongPhrase = false
        let p = phrase?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard let ok = await work({ try s.upgradeProve(accountPhrase: p) }) else { return }
        guard ok else { wrongPhrase = true; return }
        guard let pl = await work({ try s.upgradePlan(target: nil) }) else { return }
        plan = pl
        if resuming, let saved = Self.savedChoice() {
            // The journal fixes the target and the rule: run again with the same ones.
            let parts = saved.split(separator: "|").map(String.init)
            choice = parts[0] == "separate" ? .separate : .merge(String(parts[0].dropFirst(6)))
            rule = parts.count > 1 ? .keepNewer : .keepBoth
            await run()
            return
        }
        step = .preview
    }

    func afterPreview() {
        error = nil
        if creating { Task { await createRun() }; return }
        if hasAccountVaults { choice = nil; step = .choose } else { choice = .separate; Task { await run() } }
    }

    func afterChoice() async {
        guard let c = choice else { return }
        if case .merge(let id) = c {
            let s = session
            guard let pl = await work({ try s.upgradePlan(target: .merge(intoVaultId: id)) }) else { return }
            plan = pl
            if !pl.duplicates.isEmpty { rule = nil; step = .duplicates; return }
        }
        await run()
    }

    func run() async {
        guard let c = choice else { return }
        let target: UpgradeTargetFfi
        switch c { case .separate: target = .separate; case .merge(let id): target = .merge(intoVaultId: id) }
        let r = rule ?? .keepBoth
        var tag: String
        switch c { case .separate: tag = "separate"; case .merge(let id): tag = "merge:\(id)" }
        if r == .keepNewer { tag += "|newer" }
        Self.saveChoice(tag)
        done = 0; total = 0; step = .progress
        let s = session
        let bridge = ProgressBridge { [weak self] d, t in
            Task { @MainActor in
                guard let self else { return }
                self.done = d; self.total = t
                // The resume note follows the upload: a relaunch after a stop reads it (PI-O17).
                if t > 0 { Self.saveResumeNote(ResumeNote(email: self.email, done: self.itemsDone, total: self.itemsTotal)) }
            }
        }
        guard let rep = await work({ try s.upgradeRun(target: target, rule: r, progress: bridge) }) else { step = .failed; return }
        report = rep
        await finalize()
    }

    /// Whether the offline vault had Face ID when the upgrade began (carried over to the account seal).
    private var faceWasOn = false

    /// After a verified run: finalize (wipes the local copy), then seal the account master as at sign-in.
    func finalize() async {
        let s = session
        step = .progress
        if !finalized { faceWasOn = app.localFaceIdOn() || faceWanted }   // the finalize below wipes the local store and its Face ID item
        if !finalized {
            // The seal calls need the account side of the session, which exists only after `upgradeFinalize` (in local mode
            // core answers `needs_account`): sealing runs right after it, and a failed seal is retried from the failed
            // step (`finalized` stays true, the account is signed in and holds the data).
            guard await work({ try s.upgradeFinalize() }) != nil else { step = .failed; return }
            finalized = true
            app.handOffToAccount()   // the offline vault file is gone: a lock from here is the account lock
        }
        if !sealed {
            guard await app.sealAfterUpgrade(email: email, password: password, generated: generatedPassword, faceWasOn: faceWasOn) else { error = app.error; step = .failed; return }
            sealed = true
        }
        // The crate wrote the entry before the upload (create path, words from the vault's seal); this completes or adds
        // it for the sign-in path, with the account password.
        app.ensureKeyEntryLater(s, password: password)
        password = ""
        Self.clearChoice()
        // Fresh path: the words come next (the account was made at the password step), or, after the paywall, the vault.
        if fresh { if faceDone { await app.finishUpgrade() } else { step = .words }; return }
        step = .done
    }

    /// Retry after a failure: re-run the copy (the journal resumes), or only the finalize/seal when the copy verified.
    func retry() async {
        error = nil
        if creating { await createRun() } else if report != nil || finalized { await finalize() } else { await run() }
    }

    func openVault() async { await app.finishUpgrade() }

    /// The server took a purchase (and it was finished): carry on where sync was refused.
    func planActivated() async {
        needsPlan = false; error = nil
        if refusedWrite { app.error = nil; app.planRefused = false; return }
        if plan == nil && !creating { step = .prove; return }   // refused before the copy began: the next tap on the prove step goes on
        await retry()
    }
}

extension UpgradeModel {
    /// Before the run: the local vault stays as it was. A sign-in locked the session, so the app goes back to its lock screen.
    func cancel() {
        guard canCancel else { return }
        if Self.shouldAbortOnCancel(touched: touched, finalized: finalized, verified: report != nil) {
            _ = try? session.upgradeAbort()   // a relaunch must not offer Resume for a run the user cancelled
            Self.clearChoice()
        }
        if touched && !finalized { app.lock() }
    }
}

#if DEBUG
/// DEBUG only, compiled out of Release: makes an offline vault with sample logins from the environment and exits.
/// BB_SEED_LOCAL_OUT (file for the words), BB_SEED_LOCAL_PASSWORD, BB_SEED_LOCAL_TITLES ("a|b|c"; "title~url~username" makes
/// a login that duplicates an account item with the same first URL and username). Localhost only.
enum UpgradeDebugSeed {
    static func runIfRequested() async {
        let env = ProcessInfo.processInfo.environment
        guard let out = env["BB_SEED_LOCAL_OUT"], let pw = env["BB_SEED_LOCAL_PASSWORD"] else { return }
        let titles = (env["BB_SEED_LOCAL_TITLES"] ?? "Local one|Local two").split(separator: "|").map(String.init)
        let base = AppModel.apiBase
        precondition(base.hasPrefix("http://localhost") || base.hasPrefix("http://127.0.0.1"), "seed runs against localhost only")
        let result: String = await Task.detached {
            do {
                let fetch = URLSessionFetch(base: base)
                let c = try LocalCreate.begin()
                let words = try c.words()
                try c.acknowledgeSaved()
                let s = try c.finish(storage: GroupStorage.shared, fetch: fetch, password: pw, nowMs: Int64(Date().timeIntervalSince1970 * 1000))
                let vaults = try Decode.vaults(try s.listVaults())
                guard let v = vaults.first else { return "error: no vault\n" }
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                for spec in titles {
                    let p = spec.split(separator: "~", omittingEmptySubsequences: false).map(String.init)
                    let t = p[0]
                    let user = p.count > 2 ? "{\"id\":\"\(newId())\",\"name\":\"username\",\"kind\":\"text\",\"value\":\"\(p[2])\"}," : ""
                    let urls = p.count > 1 ? "\"\(p[1])\"" : ""
                    let j = "{\"v\":2,\"type\":\"login\",\"title\":\"\(t)\",\"fields\":[\(user){\"id\":\"\(newId())\",\"name\":\"password\",\"kind\":\"hidden\",\"value\":\"local-\(t.count)-pw\"}],\"urls\":[\(urls)],\"notes\":\"\",\"tags\":[],\"favorite\":false,\"pinned\":false,\"passkeys\":[],\"attachments\":[],\"created\":\(now - 86_400_000),\"updated\":\(now)}"
                    _ = try s.saveItem(vaultId: v.id, itemId: newId(), itemJson: j, baseRevision: 0)
                }
                s.lock()
                return "words: \(words)\n"
            } catch { return "error: \(AppModel.message(error)) (\(error))\n" }
        }.value
        try? result.write(toFile: out, atomically: true, encoding: .utf8)
        exit(result.hasPrefix("error") ? 1 : 0)
    }
}
#endif
