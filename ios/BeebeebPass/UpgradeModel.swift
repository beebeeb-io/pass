import BeebeebWide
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

/// Asked right before the offline vault is erased, with its store locked: an entry AutoFill kept after `settle` stops it.
private final class NothingWaits: EraseGuard, @unchecked Sendable {
    private let left: Set<String>
    init(_ left: Set<String>) { self.left = left }
    func mayErase() -> Bool { UnsavedLogins.ids().isSubset(of: left) }
}

/// "Turn on sync": sign in on the offline vault's own session, prove the account key, preview, choose, copy, verify, finalize.
/// The session is the app's local PassSession; after `upgradeFinalize` it is the account session and the account master
/// is sealed into the KeyStore as at sign-in.
@MainActor
final class UpgradeModel: ObservableObject {
    @Published var step: UpgradeStep = .intro
    @Published var busy = false
    /// A copy that a lock cut off is still stopping: the prove step says why its button waits.
    @Published var waitsForEarlier = false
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
    /// Always false now: the person types their own master password (no generated one, so Face ID can unlock it).
    private let generatedPassword = false

    private unowned let app: AppModel
    private var session: PassSession
    private var password = ""
    /// The account's 12 words as typed at the prove step, kept only until the entry Beebeeb Pass has them (`finalize`).
    private var provedWords: String?
    private(set) var finalized = false
    private var sealed = false
    private var accountMade = false
    private var needsUpload = false
    private var touched = false   // a sign-in or a new account was begun: Cancel has something to end
    /// Making the account itself was begun. Before that, what `touched` stands for is an earlier sign-in, which Cancel only ends.
    private var createBegun = false
    /// Cancel ended the sign-in: a call that still ran answers to nobody, and no next one starts.
    private var left = false
    /// Swiping the page away ends nothing, so that works only while there is nothing to end; after that Cancel closes it.
    var swipeCloses: Bool { canCancel && !touched }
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
    /// Cancel stops a started upgrade, never one that is finalized.
    nonisolated static func shouldAbortOnCancel(touched: Bool, finalized: Bool) -> Bool { touched && !finalized }
    /// Cancel locks Pass only when an account was being made. After a sign-in the offline vault is still open and stays so.
    nonisolated static func locksOnCancel(touched: Bool, finalized: Bool, creating: Bool) -> Bool { touched && !finalized && creating }

    init(app: AppModel, resuming: Bool = false) {
        self.app = app; self.session = app.session; self.resuming = resuming
    }

    // MARK: derived

    var localItems: Int { Int(plan?.vaults.reduce(0) { $0 + $1.items } ?? 0) }
    /// The account has a vault of its own to merge into. Someone else's vault is no reason to ask.
    var hasAccountVaults: Bool { !Self.mergeTargets(plan).isEmpty }
    /// Set when the choice puts items into an own vault that others are in: its name, for the question before the copy.
    @Published var askShared: String?

    /// The vaults a merge may go into: the account's own. One that someone else shared is never offered.
    nonisolated static func mergeTargets(_ plan: UpgradePlanFfi?) -> [AccountVaultFfi] {
        (plan?.accountVaults ?? []).filter { $0.role == "owner" }
    }

    /// The own vault with members or open invites that `choice` writes to, if any: the target of a merge, or a kept
    /// account copy that Keep separate goes back into.
    nonisolated static func sharedVault(_ choice: UpgradeChoice, _ plan: UpgradePlanFfi?) -> String? {
        mergeTargets(plan).first { v in
            guard v.shared else { return false }
            switch choice {
            case .merge(let id): return v.id == id
            case .separate: return plan?.alreadyInAccount.contains(v.id) ?? false
            }
        }?.name
    }

    /// What Keep separate does, as the card says it: its own vault under the name it gets, or, when the account still has
    /// this vault (Go offline keeps it), back into that one.
    nonisolated static func separateDetail(_ plan: UpgradePlanFfi?) -> String {
        guard let plan, !plan.vaults.isEmpty else { return "Adds it as its own vault, next to the account's vaults." }
        let one = plan.vaults.count == 1, name = plan.separateNames.first ?? plan.vaults[0].name
        if !plan.alreadyInAccount.isEmpty {
            return (one ? "'\(name)' is already in your account." : "Vaults your account already has are updated, not added again.")
                + " Nothing there is removed. An item changed in both places appears twice, and one you deleted there comes back if it is still on this \(BBDevice.word)."
        }
        return one ? "Adds it as its own vault, '\(name)', next to the account's vaults." : "Adds each as its own vault, next to the account's vaults."
    }

    /// What Merge does, as the card says it. When the account still has this vault, items merged into another one are there twice.
    /// Merged into that same vault they are matched with the ones there, so nothing is said then, nor before the choice when
    /// that vault can be picked.
    nonisolated static func mergeDetail(_ plan: UpgradePlanFfi?, _ choice: UpgradeChoice? = nil) -> String {
        let line = String(localized: "Moves every item into a vault you pick. If a login is already in that vault, you choose what happens.")
        guard let plan, !plan.alreadyInAccount.isEmpty else { return line }
        var into = mergeTargets(plan).map(\.id)
        if case .merge(let id) = choice { into = [id] }
        guard into.allSatisfy({ id in plan.alreadyInAccount.contains { $0 != id } }) else { return line }
        return line + " " + String(localized: "This vault is already in your account, so its items will be there twice. Choose Keep separate to only update them.")
    }

    /// The vault the done step names: the one the items went into.
    nonisolated static func doneVault(_ choice: UpgradeChoice?, _ plan: UpgradePlanFfi?) -> String {
        if case .merge(let id) = choice, let v = plan?.accountVaults.first(where: { $0.id == id }) { return v.name }
        guard let plan, plan.vaults.count == 1 else { return plan?.vaults.isEmpty ?? true ? "Personal" : "your account" }
        return plan.separateNames.first ?? plan.vaults[0].name
    }

    var canCancel: Bool { step != .progress && step != .done }
    /// The item count the done step names: the verified run's, or the preview's on the create path. The run proves the vault's
    /// own entry too; it is no item of the person's, so it is not in the number.
    var itemsUploaded: Int { report.map { Int($0.itemsOk) - keyEntries } ?? localItems }
    /// How many "Beebeeb Pass" entries `report` counts.
    private var keyEntries = 0
    /// The run's `total` counts steps: one per new vault (Keep separate), one per item, one per attachment. The
    /// progress line counts items, so the vault steps (they come first) are taken off: 5 items read "of 5", not "of 6".
    private var vaultSteps: UInt64 { choice == .separate ? UInt64(plan?.vaults.count ?? 0) : 0 }
    var itemsTotal: UInt64 { localItems > 0 ? UInt64(localItems) : (total > vaultSteps ? total - vaultSteps : total) }
    var itemsDone: UInt64 { min(itemsTotal, done > vaultSteps ? done - vaultSteps : 0) }

    /// Seconds the run waits because the server asked it to slow down; 0 when it does not wait.
    var waitingSecs: UInt64 { session.upgradeWaiting() }
    private var stopped = false
    /// The person ends that wait: the run stops at the failed step, where Try again goes on.
    func stopWaiting() { stopped = true; session.upgradeStopWaiting() }

    /// The last call was refused for the password: its line, for the password step.
    private var passwordRefused = false
    /// The fixed code of the last call's failure; "" when it did not fail.
    private var lastCode = ""

    /// Whether the account can be there although making it failed with this code: a refusal came before it, no answer says nothing.
    nonisolated static func accountMayExist(after code: String) -> Bool {
        !PassAuthBackend.signUpRefusals.contains(code)
            && !["invalid_code", "password_breached", "weak_password", "breach_check_failed", "rate_limited"].contains(code)
    }

    private func fail(_ e: Error) {
        lastCode = PassAuthBackend.kitError(e).code
        if stopped { error = nil; return }   // the person's own stop is no error
        if case PassFfiError.Failed(let m) = e { passwordRefused = Self.passwordLine(m) != nil }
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

    /// The sign-up screen's own sentence for a password that is leaked, too short or could not be checked.
    nonisolated static func passwordLine(_ raw: String) -> String? {
        let e = AccountKitError(code: PassAuthBackend.code(raw: raw))
        return ["password_breached", "weak_password", "breach_check_failed"].contains(e.code) ? SignUpFlowView.message(e) : nil
    }

    nonisolated static func calm(code raw: String) -> String? {
        if let line = passwordLine(raw) { return line }
        let refusal = PassAuthBackend.code(raw: raw)
        if PassAuthBackend.signUpRefusals.contains(refusal) { return SignUpFlowView.message(AccountKitError(code: refusal)) }
        let table: [(String, String)] = [
            ("account_deleted", "This account was deleted. To use Beebeeb again, create an account with another email address."),
            ("needs_account", "Sign-in for sync isn't available yet. Your local vault is untouched."),
            ("not_local", "This vault is already using an account."),
            ("not_proven", "Confirm your master key first, then try again."),
            ("wrong_key", "That master key doesn't match this account."),
            ("verify_failed", "Your vault stays on this \(BBDevice.word), because not everything in it was found in your account."),
            ("sign_in_required", "Your sign-in ended. Sign in again to continue."),
            ("no_session_token", "Your sign-in ended. Sign in again to continue."),
            ("partial_token_expired", "Your sign-in ended. Sign in again to continue."),
            ("locked", "Unlock your vault and try again."),
            ("unauthorized", "Your sign-in ended. Sign in again to continue."),
            ("device_revoked", "This \(BBDevice.word) was signed out from another device. Sign in again to continue. Nothing was removed."),
            ("pass_not_enabled", AppModel.syncNeedsPlanCopy),
            ("key_binding_missing", "Sign in with your password once on this device, then try again."),
            ("not_your_vault", "That vault belongs to someone else. Your items stay on this \(BBDevice.word). Choose a vault of your own."),
            ("travel_mode_on", "Travel mode is on in your account. Turn it off, then try again."),
            ("key_entry_protected", "Others can open that vault, so your 12 words can't go into it. Make a vault in your account that only you can open, then try again."),
            ("quota", "Your account is out of storage. Free some space and try again."),
            ("account_vault_empty", "That vault has nothing to merge into. Choose Keep separate instead."),
        ]
        for (k, v) in table where raw.contains(k) { return v }
        let l = raw.lowercased()
        if l.contains("500") || l.contains("502") || l.contains("503") || l.contains("server") {
            return "Beebeeb couldn't be reached right now. Try again in a moment."
        }
        return nil
    }

    /// Nil too when the person went back or cancelled meanwhile: the answer belongs to a page that is gone.
    private func work<T>(_ body: @escaping @Sendable () throws -> T) async -> T? {
        guard !left else { return nil }
        let at = step
        busy = true; error = nil; stopped = false; passwordRefused = false; lastCode = ""
        defer { busy = false }
        do {
            let r = try await Task.detached(priority: .userInitiated, operation: body).value
            return left || step != at ? nil : r
        }
        catch { if step == at { fail(error) }; return nil }
    }

    // MARK: lock

    /// Pass locked under this flow (and may be open again since): its session does nothing any more. Not on the fresh path,
    /// which has no lock and drops its session itself.
    var lockedOut: Bool { !fresh && (app.session !== session || app.stage == .locked || app.stage == .localLocked) }

    /// What was typed goes with the lock. The journal stays: the next unlock offers Resume.
    func wipe() {
        password = ""; provedWords = nil; emailCode = ""
        if !fresh { unsure = nil }   // it holds the password too
    }

    /// A copy that a lock cut off can still run after the next unlock. It ends first (the lock of its session waits for it):
    /// two at once would put items in the account twice.
    private func earlierRunEnds() async {
        busy = true; waitsForEarlier = true
        defer { busy = false; waitsForEarlier = false }
        await app.pendingLock?.value
    }

    /// The copy was refused before anything was written: the 12 words would go into a vault others can open, and
    /// the account has none that only this person can open.
    /// Back to the choice, with that line; the journal of the refused one goes, or the next choice would be refused for it.
    private func chooseAgain() async -> Bool {
        let line = error
        guard line == Self.calm(code: "key_entry_protected") else { return false }
        let s = session
        guard await work({ try s.upgradeAbort() }) != nil else { return false }
        Self.clearChoice()
        choice = nil; rule = nil; step = .choose; error = line
        return true
    }

    // MARK: steps

    func start() { error = nil; step = .signIn }

    /// "Sign in with that account" on the paywall: from here it is a sign-in, also when an account was being made before.
    func signInInstead() {
        needsPlan = false; creating = false; createBegun = false
        // An account made after this is a new one. Not on the fresh path: the account that was made there holds this vault's key.
        if !fresh { accountMade = false; needsUpload = false; unsure = nil }
        plan = nil; choice = nil; rule = nil; report = nil
        start()
    }

    // MARK: create an account on the local vault (PI-A31..A37 content, then PI-O13 / O16)

    func startCreate() { error = nil; creating = true; step = .createEmail }

    /// The first-run path (the Welcome or sign-in screen's "Create a Beebeeb account"): no vault exists yet.
    func startFresh() { error = nil; fresh = true; creating = true; step = .createEmail }

    /// Steps the create bar counts: the package's sign-up counts Email, Verify, Terms, Password "of 5"; the fresh path's
    /// master key (and the Face ID offer with it) is the fifth.
    var stepTotal: Int { 5 }

    /// Back on the email step: the intro of Turn on sync, or the first screen on the fresh path (nothing was made yet).
    func backFromEmail() {
        guard !busy else { return }   // a running sign-up call would carry on and seal an account whose words were never shown
        error = nil
        if fresh {
            if unsure != nil { Task { await leaveUnsure() } } else { app.cancelSignUp() }
            return
        }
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
    /// The last request got no usable answer, so the account can exist on this vault's key: a sign-in tells. On the fresh path the vault stays until then.
    private var unsure: (email: String, password: String)?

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

    /// The code was refused by `createRun`, after the package's steps: what its screen opens the code step with. It reads this only
    /// when it is made anew; on the way in the screen is there already and the password is empty.
    var codeRefused: (email: String, password: String)? { step == .createVerify ? (email, password) : nil }

    func kitTermsAccepted() { error = nil; step = .createPassword }

    /// The password step. Fresh path: the vault is made with this one password and the account at once on its key (a
    /// failure before the account exists throws for the screen and erases that vault). Turn on sync: the local vault's
    /// counts are read for the preview. `kitCreated` follows when this returns.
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

    /// The package's flow ended: the preview (Turn on sync), or the upload and seal (fresh path), or where a failed upload
    /// of a made account goes on.
    func kitCreated() {
        if let next = kitNext { kitNext = nil; step = next; return }   // keeps the failed step's line
        error = nil
        if fresh { Task { await createRun() } } else { step = .preview }
    }

    /// Whether the account was made after all: its password signs in and this vault's key is the account's. Throws when nobody can say.
    private func madeAfterAll(_ s: PassSession, _ em: String, _ pw: String) async throws -> Bool {
        let signedIn: Bool
        do {
            signedIn = try await kitWork { try s.upgradeSignIn(email: em, password: pw) == .signedIn }
        } catch {
            // Only the sign-in's own refusal says there is no such account.
            if ["wrong_password", "account_deleted"].contains(PassAuthBackend.kitError(error).code) { return false }
            throw error
        }
        guard signedIn else { throw AccountKitError(code: "failed") }
        // The password was right: a fault from here on, a 401 too, never counts as "no account".
        return try await kitWork { try s.upgradeProve(accountPhrase: nil) }
    }

    /// It was made: `kitCreated` starts the upload, then come the words. The crate did not write the key entry on this way, so `finalize` gets the words.
    private func nowMade() {
        unsure = nil; accountMade = true; needsUpload = true
        provedWords = app.localWords.joined(separator: " ")
    }

    /// Turn on sync: the last answer can get lost after the account was made. A sign-in tells. True: it was made, the upload comes next.
    private func madeHere(_ signedIn: Bool, _ s: PassSession, _ em: String, _ pw: String) async -> Bool {
        guard !fresh, !signedIn, !lockedOut, Self.accountMayExist(after: lastCode) else { return false }
        let line = error
        unsure = (em, pw)
        guard let made = try? await madeAfterAll(s, em, pw) else { error = line; return false }   // nobody can say yet: Try again asks first
        unsure = nil
        error = made ? nil : line
        if made { foundMade(s) }
        return made
    }

    /// Turn on sync: the account is there on this vault's key, the upload comes next. The call that got lost may not have put the
    /// 12 words in the key entry, so `finalize` gets them while this vault still has them.
    private func foundMade(_ s: PassSession) {
        accountMade = true; needsUpload = true
        if !lockedOut, let words = try? s.localPhraseWords() { provedWords = words.joined(separator: " ") }
    }

    /// Back out while nobody knows whether the account exists: asked once more. No account: the vault goes, as after any failed try.
    /// Else the vault opens offline (it holds its words); Turn on sync signs in later.
    private func leaveUnsure() async {
        if let u = unsure, (try? await madeAfterAll(session, u.email, u.password)) == false {
            unsure = nil; localMade = false
            await app.dropFreshVault()
            app.cancelSignUp()
            return
        }
        await leaveFresh()
    }

    private func kitCreateFresh() async throws {
        if let u = unsure {
            if try await madeAfterAll(session, u.email, u.password) {
                guard password == u.password else { throw AccountKitError(code: "first_password") }
                email = u.email
                nowMade()
                return
            }
            unsure = nil; localMade = false
            await app.dropFreshVault()
        }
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
            // No answer, or a fault after the server had saved the account: a sign-in tells. While that has no answer either, the vault stays.
            if Self.accountMayExist(after: PassAuthBackend.kitError(error).code) {
                unsure = (em, pw)
                if try await madeAfterAll(s, em, pw) { nowMade(); return }
                unsure = nil
            }
            if Self.shouldDropFreshVault(fresh: fresh, localMade: localMade, signedIn: signedIn) {
                localMade = false
                await app.dropFreshVault()
            }
            // A refused code: the package's flow goes back to its code step by itself, with its own line there.
            if PassAuthBackend.kitError(error).code == "invalid_code" { emailCode = ""; step = .createVerify }
            throw error
        }
    }

    /// Every item of a vault, the trash included, as the crate's `load_local` reads it: all of it goes up.
    private nonisolated static func allItems(_ s: PassSession, _ vaultId: String) throws -> [(id: String, item: PassItem)] {
        struct Rows: Decodable { struct Row: Decodable { let id: String; let deleted: Bool; let item: PassItem? }; let items: [Row] }
        return try JSONDecoder().decode(Rows.self, from: Data(try s.pullItems(vaultId: vaultId, since: 0).utf8)).items
            .compactMap { r in r.deleted ? nil : r.item.map { (r.id, $0) } }
    }

    /// The older versions of these items, which do not go up. One that cannot be read counts as none, as in the crate's plan.
    private nonisolated static func olderVersions(_ s: PassSession, _ vaultId: String, _ ids: [String]) -> UInt64 {
        ids.reduce(0) { n, id in
            let list = (try? s.itemHistory(vaultId: vaultId, itemId: id)).flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [Any] }
            return n + UInt64(list?.count ?? 0)
        }
    }

    /// The ids of the vault's own "Beebeeb Pass" entries. None when they cannot be read: only numbers on the screen depend on it.
    private nonisolated static func keyEntries(_ s: PassSession, _ vaultId: String) -> [String] {
        ((try? allItems(s, vaultId)) ?? []).filter { $0.item.type == "account" }.map(\.id)
    }

    private nonisolated static func keyEntries(_ s: PassSession) -> Int {
        ((try? Decode.vaults(try s.listVaults())) ?? []).reduce(0) { $0 + keyEntries(s, $1.id).count }
    }

    /// The crate's plan as the preview shows it: without the vault's own entry, as `localPlan`. The run and its proof do not read this.
    private nonisolated static func shown(_ plan: UpgradePlanFfi, _ s: PassSession) -> UpgradePlanFfi {
        var p = plan
        for i in p.vaults.indices {
            let v = p.vaults[i], own = keyEntries(s, v.id)
            p.vaults[i].items -= min(v.items, UInt64(own.count))
            p.vaults[i].historyDropped -= min(v.historyDropped, olderVersions(s, v.id, own))
        }
        return p
    }

    /// What the local vaults hold, in the shape of the upgrade plan (no account vaults, no duplicates).
    nonisolated static func localPlan(_ s: PassSession) throws -> UpgradePlanFfi {
        var out: [PlanVaultFfi] = []
        for v in try Decode.vaults(try s.listVaults()) {
            let rows = try allItems(s, v.id).filter { $0.item.type != "account" }, items = rows.map(\.item)
            let files = items.flatMap(\.attachments)
            out.append(PlanVaultFfi(id: v.id, name: v.name, items: UInt64(items.count),
                                    passkeys: UInt64(items.reduce(0) { $0 + $1.passkeys.count }),
                                    totp: UInt64(items.filter { $0.totp != nil }.count),
                                    attachments: UInt64(files.count), attachmentBytes: files.reduce(0) { $0 + UInt64(max(0, $1.size)) },
                                    historyDropped: olderVersions(s, v.id, rows.map(\.id))))
        }
        return UpgradePlanFfi(vaults: out, accountVaults: [], sameRoot: true, duplicates: [], alreadyInAccount: [], separateNames: out.map(\.name))
    }

    /// Creates the account on this iPhone's own key (c2), uploads and verifies, then finalizes and seals as at sign-in.
    func createRun() async {
        guard step != .progress else { return }   // a second tap: another createAccount would end the first one's sign-in
        let job = LongJob.begin("pass-upgrade"); defer { LongJob.end(job) }
        let s = session, em = email, pw = password, code = emailCode, base = AppModel.apiBase
        let keep = generatedPassword
        done = 0; total = 0; step = .progress; error = nil
        touched = true; createBegun = true
        await earlierRunEnds()
        guard !lockedOut else { wipe(); step = .failed; return }
        // The last try got no answer: whether it made the account is asked first, for its email code works only once.
        if !accountMade, !fresh, let u = unsure {
            do {
                if try await madeAfterAll(s, u.email, u.password) { foundMade(s) }
                unsure = nil
            } catch {
                if lockedOut { wipe() }
                self.error = needsPlan ? nil : Self.calm(error)
                step = .failed
                return
            }
            guard !lockedOut else { wipe(); step = .failed; return }
        }
        if !accountMade {
            let ok: Bool? = await work({
                UnsavedLogins.flush(session: s)   // they go up with the vault
                if keep { try s.createAccountGenerated(email: em, password: pw, emailCode: code, apiBase: base) }
                else { try s.createAccount(email: em, password: pw, emailCode: code, apiBase: base) }
                Self.saveChoice("separate")   // it wrote the journal: after a lock, Resume goes on with the same choice
                return true
            })
            // Signed in after this call = it made the account and then failed in the upload: Try again resumes at the
            // upload. Asked only here: a sign-in from before this call can be another account's, and `madeHere` signs in itself.
            let signedIn = ok == nil && s.isSignedIn()
            if ok == nil, !(await madeHere(signedIn, s, em, pw)) {
                guard !lockedOut else { wipe(); step = .failed; return }
                if signedIn { accountMade = true; needsUpload = true }
                let wrongCode = !signedIn && error == String(localized: "That code is wrong or expired. Check it or ask for a new one.")
                if wrongCode { emailCode = ""; error = nil }   // the code step says it, under its field
                if fresh {
                    if Self.shouldDropFreshVault(fresh: fresh, localMade: localMade, signedIn: signedIn) {
                        localMade = false
                        await app.dropFreshVault()
                    }
                    step = Self.freshAfterFailure(needsPlan: needsPlan, signedIn: signedIn, wrongCode: wrongCode, faceDone: faceDone)
                    return
                }
                // A wrong or expired code and a refused password go back to their step; anything else stays on the failed screen.
                step = wrongCode ? .createVerify : passwordRefused ? .createPassword : .failed
                return
            }
            guard !lockedOut else { wipe(); step = .failed; return }
            accountMade = true
        }
        if needsUpload {
            let bridge = ProgressBridge { [weak self] d, t in Task { @MainActor in self?.done = d; self?.total = t } }
            guard let (rep, own) = await work({ UnsavedLogins.flush(session: s); Self.saveChoice("separate"); return (try s.upgradeRun(target: .separate, rule: .keepBoth, progress: bridge), Self.keyEntries(s)) }) else { step = fresh ? Self.freshAfterFailure(needsPlan: needsPlan, signedIn: true, wrongCode: false, faceDone: faceDone) : .failed; return }
            report = rep; keyEntries = own; needsUpload = false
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
        let s = session, at = step
        wrongPhrase = false
        await earlierRunEnds()
        guard !lockedOut, step == at else { return }   // closed, locked or gone back during that wait
        let p = phrase?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard let ok = await work({ try s.upgradeProve(accountPhrase: p) }) else { return }
        guard ok else { wrongPhrase = true; return }
        provedWords = p?.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        // A copy that was left half done (the sheet was closed) is stopped first: this is a new choice, and what is
        // already in the account is not copied twice. The same when nothing says what was chosen.
        if !resuming || Self.savedChoice() == nil { guard await work({ try s.upgradeAbort() }) != nil else { return } }
        guard let pl = await work({ Self.shown(try s.upgradePlan(target: nil), s) }) else { return }
        plan = pl
        if resuming, let saved = Self.savedChoice() {
            // The journal fixes the target and the rule: run again with the same ones.
            let parts = saved.split(separator: "|").map(String.init)
            choice = parts[0] == "separate" ? .separate : .merge(String(parts[0].dropFirst(6)))
            rule = parts.count > 1 ? .keepNewer : .keepBoth
            // The vault may have been shared since the choice was made.
            if let choice, let name = Self.sharedVault(choice, plan) { askShared = name; return }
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
            guard let pl = await work({ Self.shown(try s.upgradePlan(target: .merge(intoVaultId: id)), s) }) else { return }
            guard choice == c else { return }   // another one was tapped meanwhile: Continue asks again, for that one
            plan = pl
        }
        if let name = Self.sharedVault(c, plan) { askShared = name; return }
        await afterShared()
    }

    /// The choice stands (nobody else is in the vault, or the person said yes): the duplicates, then the copy.
    func afterShared() async {
        askShared = nil
        if case .merge = choice, !(plan?.duplicates.isEmpty ?? true) { rule = nil; step = .duplicates; return }
        await run()
    }

    /// The answer is no: back to the choice. A resumed run already had one, which is dropped first; what it copied stays in
    /// the account and is found there.
    func sharedDeclined() async {
        askShared = nil
        guard step == .prove else { return }
        let s = session
        guard await work({ try s.upgradeAbort() }) != nil else { return }
        Self.clearChoice()
        choice = nil; rule = nil; step = .preview
    }

    func run() async {
        guard let c = choice else { return }
        let job = LongJob.begin("pass-upgrade"); defer { LongJob.end(job) }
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
        guard let (rep, own) = await work({ UnsavedLogins.flush(session: s); return (try s.upgradeRun(target: target, rule: r, progress: bridge), Self.keyEntries(s)) }) else {
            if await !chooseAgain() { step = .failed }
            return
        }
        report = rep; keyEntries = own
        await finalize()
    }

    nonisolated static var stillWaiting: String {
        String(localized: "A password AutoFill kept is not in your vault yet. Check that this \(BBDevice.word) has free space.")
    }

    /// Whether the offline vault had Face ID when the upgrade began (carried over to the account seal).
    private var faceWasOn = false

    /// After a verified run: finalize (wipes the local copy), then seal the account master as at sign-in.
    func finalize() async {
        let job = LongJob.begin("pass-upgrade"); defer { LongJob.end(job) }
        // Locked during the copy: nothing is erased, the next unlock offers Resume.
        guard !lockedOut else { wipe(); step = .failed; return }
        let s = session
        step = .progress
        app.offlineCopyBegan()   // a lock between the erase and the seal would leave neither vault open: it waits
        defer { app.offlineCopyEnded() }
        if !finalized { faceWasOn = app.localFaceIdOn() || faceWanted }   // the finalize below wipes the local store and its Face ID item
        if !finalized {
            // The seal calls need the account side of the session, which exists only after `upgradeFinalize` (in local mode
            // core answers `needs_account`): sealing runs right after it, and a failed seal is retried from the failed
            // step (`finalized` stays true, the account is signed in and holds the data).
            // Proves once more that the account has everything; refused when it does not (AutoFill saved a login after
            // the copy, 144): Try again copies it, then finalizes.
            BackupEngine.shared.noteVault()   // while the vault is still here: the question after it is about this one's backup
            // A password AutoFill kept for this vault goes into it first; while one waits nothing is erased.
            guard await work({ () -> Void in
                guard let left = UnsavedLogins.settle(session: s) else { throw PassFfiError.Failed(message: Self.stillWaiting) }
                try s.upgradeFinalize(check: NothingWaits(left))
            }) != nil else { report = nil; needsUpload = creating; step = .failed; return }
            finalized = true
            app.handOffToAccount()   // the offline vault file is gone: a lock from here is the account lock
            BackupEngine.shared.movedToAccount()   // its backup stops; after a lock before the done step's question Home asks it
        }
        if !sealed {
            guard await app.sealAfterUpgrade(email: email, password: password, generated: generatedPassword, faceWasOn: faceWasOn) else { error = app.error; step = .failed; return }
            sealed = true
        }
        // The crate wrote the entry before the upload (create path, words from the vault's seal); this completes or adds
        // it for the sign-in path. The account password was typed, so it is not in the entry (Guus 12-22).
        // Waited for: a lock that came meanwhile happens after it, and takes the words with it.
        await app.ensureKeyEntry(s, words: provedWords)
        password = ""; provedWords = nil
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
    /// Before the run: the local vault stays as it was. After a sign-in it is still open, so the person is back where they were;
    /// an account that was being made goes back to the lock screen.
    func cancel() {
        guard canCancel else { return }
        if !fresh { unsure = nil }
        // A relaunch must not offer Resume for a run the user cancelled.
        if Self.locksOnCancel(touched: touched, finalized: finalized, creating: creating && createBegun) {
            do { _ = try session.upgradeAbort(); Self.clearChoice() } catch {}
            app.lock()
        } else if Self.shouldAbortOnCancel(touched: touched, finalized: finalized) {
            left = true
            password = ""; provedWords = nil
            // The choice goes at once: a next try may make its own. When the journal can't be removed, `prove` stops it, for nothing says what was chosen.
            Self.clearChoice()
            // Only while a call of this page runs: a purchase that is being handed over is not cut off.
            let s = session
            let f: URLSessionFetch? = busy ? app.appFetch : nil
            Task.detached(priority: .userInitiated) {
                await f?.stopRunning()     // a sign-in or a check that still runs holds the session: the vault would wait for it
                _ = try? s.upgradeLeave()  // the journal and the sign-in go in one call: between two calls a next try could sign in and be signed out
            }
        }
        // The offline vault is gone and its lists with it: the account's vaults open.
        if finalized { let app = app; Task { await app.finishUpgrade() } }
    }
}

#if DEBUG
extension UpgradeModel {
    /// DEBUG only: BB_DEBUG_UPGRADE shows the choose step with made-up vaults and no account, for captures:
    /// "separate" (PI-O14), "merge" (PI-O14b), "kept" (the account still has this vault), "shared" (the question).
    nonisolated static var debugFrame: String? { ProcessInfo.processInfo.environment["BB_DEBUG_UPGRADE"] }

    func showDebugFrame(_ frame: String) {
        let kept = frame == "kept"
        email = "ann@beebeeb.io"
        plan = UpgradePlanFfi(
            vaults: [PlanVaultFfi(id: "v1", name: "Personal", items: 12, passkeys: 1, totp: 2, attachments: 0, attachmentBytes: 0, historyDropped: 0)],
            accountVaults: [AccountVaultFfi(id: kept ? "v1" : "v2", name: "Personal", role: "owner", shared: false, items: 214),
                            AccountVaultFfi(id: "v3", name: "Studio team", role: "owner", shared: true, items: 41),
                            AccountVaultFfi(id: "v4", name: "Someone else's", role: "editor", shared: false, items: 0)],
            sameRoot: false, duplicates: [], alreadyInAccount: kept ? ["v1"] : [], separateNames: [kept ? "Personal" : "Personal (iPhone)"])
        choice = frame == "merge" ? .merge("v2") : frame == "shared" ? .merge("v3") : kept ? .separate : nil
        step = .choose
        if frame == "shared" { askShared = "Studio team" }
    }
}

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
