import Foundation
import os
import LocalAuthentication
import Security
import BeebeebAccountKit
import SwiftUI


enum Stage: Equatable {
    case signedOut     // Welcome (PI-O01), or SignInView once "Sign in" was chosen
    case localSetup(LocalStep)   // PI-K10..K14: first run offline
    case localLocked   // PI-O04: the offline vault exists on this iPhone
    case signUp        // PI-A31..A44 in-app account creation
    case secondFactor
    case recovery      // signed in on this device, master key not here yet
    case locked
    case faceIdOffer   // PI-01d/e: optional step 2 after the first sign-in
    case autofillOffer // PI-S01: step 3 after the account Face ID offer
    case unlocked
}

/// All logic goes through the uniffi session (crypto, OPAQUE, sync). This only holds screen state and
/// the sealed blobs the session hands out; the blobs are ciphertext, wiped on sign-out.
@MainActor
final class AppModel: ObservableObject {
    /// Every path into `.unlocked` (password, Face ID, offers, Drive Continue, linked unlock, other-device link) starts
    /// live sync and the push registration here, so no unlock path can miss them (pass-live-sync 18).
    @Published var stage: Stage = .signedOut {
        didSet {
            // Every sign-in to an account passes one of these stages after it wrote the store: what is shown is what is stored.
            // A push can lock Pass while the iPhone is locked: the keychain cannot be read then, so what is shown stays.
            let account = stage == .locked || !localUnlocked && (stage == .faceIdOffer || stage == .unlocked)
            if account, debugStageName == nil, UIApplication.shared.isProtectedDataAvailable {
                sessionEnded = store.sessionEnded; faceIdEnabled = store.faceIdEnabled
            }
            applyStageEffect(Self.stageEffect(from: oldValue, to: stage, local: localUnlocked || readOnly))
            if (oldValue == .unlocked) != (stage == .unlocked) { AttachmentFiles.discardAll() }   // no decrypted file outlives a lock
            if oldValue == .unlocked, stage != .unlocked { choosingPlan = false; paywallSheets = []; if paywallSheet != nil { paywallSheet = nil } }   // the sheets went with the tabs
            // The root's paywall is not on the tabs: it would stay above the lock screen, and its text would show there.
            if oldValue == .unlocked, stage != .unlocked, planRefused { planRefused = false; if error == Self.planExpiredCopy { error = nil } }
        }
    }
    /// The server ended the stored session (`KeyStore.sessionEnded`): the lock screen says so and leads to a sign-in (PI-02d).
    @Published var sessionEnded = false
    /// The vault was just opened on an ended session: asks to sign in again (`SessionEndedHost`).
    @Published var askSignIn = false
    /// The account session, signed out and waiting, while `session` is the read-only one of an ended session.
    private var endedFrom: PassSession?
    /// Open on an ended session: the sealed copies on this iPhone, no server, no writes.
    var readOnly: Bool { endedFrom != nil }
    /// The error text of the last failed `run`, before `message` made it calm.
    private var lastFailure = ""
    @Published var busy = false
    @Published var error: String? {
        didSet {
            guard Self.refusesPlan(error, stage: stage, local: localUnlocked) else { return }
            showPlanPaywall()
            if error != Self.planExpiredCopy { error = Self.planExpiredCopy }   // setting a @Published here runs this didSet again
        }
    }
    /// A signed-in synced account was refused with pass_not_enabled (its plan ended): the paywall is up.
    @Published var planRefused = false
    /// The same while a sheet is open (`paywallAboveSheet`): the id of the sheet the paywall is on. The root's cover would take
    /// the sheet's place, and what was typed in it would be gone.
    @Published var paywallSheet: UUID?
    /// The open sheets that show the paywall on top of themselves, the newest last.
    var paywallSheets: [UUID] = []
    /// The paywall of Settings > Account is open (`PlanHost`): the root's cover would take its place.
    var choosingPlan = false
    private func showPlanPaywall() {
        if choosingPlan { return }
        if let sheet = paywallSheets.last { paywallSheet = sheet } else { planRefused = true }
    }
    /// Signed in with email and password on an account with no plan: the paywall (with Use offline) comes before the key restore.
    @Published var planGate = false
    @Published var email = ""
    @Published var items: [VaultItem] = []
    @Published var vaults: [VaultInfo] = []
    @Published var selected: VaultInfo? {
        // Picking a vault clears the "left" marker. The marker is set only by leaveVault or by a vanished shared vault.
        didSet { if selected != nil { leftMarker = nil } }
    }
    /// The vault that was left: the Vault tab shows LeftVaultView (PI-22r) until another is picked.
    @Published var leftMarker: VaultInfo?
    /// Ids of the vaults shared with this account (kept by ShareModel.refresh): only these can be "left".
    var sharedVaultIds: Set<String> = [] { didSet { shareTick += 1 } }
    /// Counts the writes of `sharedVaultIds`: the identity write after an unlock waits for ShareModel.refresh with it.
    private var shareTick = 0
    /// The vault and revision of the list in `items` (ItemCache): the next load pulls only what changed since.
    var shownRevision: (vault: String, revision: UInt64)?
    /// The creation of a new account's first vault that is under way (`firstVault`).
    private var makingFirstVault: (session: PassSession, task: Task<[VaultInfo]?, Never>)?
    /// The 12 words the person just typed, until the entry Beebeeb Pass has them: a first sign-in has no vault yet to put
    /// it in, so the load that makes the vault writes it. Gone with a lock, a sign-out or a cancelled recovery: an entry that
    /// could not be written before that is made at the next unlock without them.
    var typedWords: String? { didSet { if typedWords == nil { entryRetry = nil } } }
    /// After a try that failed: the next one waits 1, 5, then 15 minutes, so the 15-second poll does not repeat it. A plan
    /// bought in the meantime (`bought`, the count of `plans.delivered` at that try) ends the wait.
    private var entryRetry: (at: Date, wait: TimeInterval, bought: Int)?
    @Published var unlockWait: Date?
    @Published var faceIdEnabled = false
    @Published var faceIdFailed = false
    @Published var biometryAvailable = KeyStore.biometryAvailable
    @Published var showSignIn = false
    @Published var driveCard: DriveCard?
    @Published var continueState: ContinueState = .idle
    @Published var localWords: [String] = []
    @Published var localChallenge: [Int] = []
    @Published var wrongWords = false
    @Published var vaultTabRequests = 0   // each bump selects the Vault tab (Open Pass after Turn on sync, from Settings)
    @Published var upgradeResume = false   // an upgrade journal is in the offline vault: offer Resume (po-i6)
    var localCreate: LocalCreate?
    #if DEBUG
    /// `-BBDebugStage <name>` (DEBUG only, compiled out of Release): opens a frame state the simulator cannot reach by hand.
    let debugStage: String? = UserDefaults.standard.string(forKey: "BBDebugStage")
    #endif

    var session: PassSession
    /// The off-main `session.lock()` of the latest `lock()`. Unlock and sign-out wait for it, so a late lock can never hit a fresh unlock.
    var pendingLock: Task<Void, Never>?
    private var copyingOffline = false, lockAfterCopy = false   // see offlineCopyBegan
    @Published var signUpStep: SignUpStep = .email
    @Published var recoveryPhrase: [String] = []
    @Published var challenge: [Int] = []
    @Published var minPassword = 12
    @Published var codeLength = 6
    @Published var resent = false
    var localUnlocked = false { didSet { if localUnlocked != oldValue { AttachmentFiles.discardAll() } } }
    @Published var link: LinkInfo?          // PI-A07..A10, shown by SignInView while set
    var linkTask: Task<Void, Never>?
    var wantsLink = false           // second factor in the middle of an other-device sign-in
    var signUp: PassSignUp?
    var finished: PassSession?   // account created by core finish; only the local seal may be retried
    var termsDone = false
    let fetch: URLSessionFetch
    var password = ""
    let store = KeyStore()
    var seam = ContinueSeam.live
    var openedWithCard = false
    var appFetch: URLSessionFetch { fetch }
    /// StoreKit side of "sync needs a plan"; its Transaction.updates listener runs from launch (init).
    lazy var plans: StoreClient = {
        let m = StoreClient(backend: PassPlanBackend(session: { [unowned self] in self.session }), app: "pass-ios")
        m.canDeliver = { [weak self] in self?.canDeliverPurchase ?? false }
        return m
    }()
    /// An approval (Ask to Buy, a bank step) can arrive while the account is being created or the offline vault is turned
    /// into a synced one: the session is signed in then (its token was used), though no account vault is open. The store
    /// checks that the purchase is this account's; a refused hand-over stays unfinished and is tried again.
    private var canDeliverPurchase: Bool {
        if planGate { return true }
        guard stage == .unlocked || stage == .signUp, !readOnly else { return false }
        return stage == .unlocked && !localUnlocked || fetch.currentToken != nil
    }
    /// Live sync socket (LiveSync.swift): open while unlocked on an account in the foreground.
    lazy var live = LiveSync(app: self)

    enum StageEffect: Equatable { case none, startAccount, stop }

    /// What a stage change does to live sync and push: entering `.unlocked` on an account starts both; leaving it stops
    /// the socket. The offline vault has neither.
    nonisolated static func stageEffect(from old: Stage, to new: Stage, local: Bool) -> StageEffect {
        if new == .unlocked, old != .unlocked { return local ? .none : .startAccount }
        if old == .unlocked, new != .unlocked { return .stop }
        return .none
    }

    func applyStageEffect(_ e: StageEffect) {
        switch e {
        case .none: break
        case .startAccount:
            guard debugStageName == nil else { return }   // a DEBUG frame state has no server session
            live.start()
            Task { await plans.deliverUnfinished() }
            PushSync.shared.accountUnlocked(self)
        case .stop: live.stop()
        }
    }

    /// When the app last went to the background (nil while in the foreground). The silent-push refresh checks the
    /// auto-lock deadline against it: the in-memory key is not used past that deadline.
    var backgroundedAt: Date?
    private var lifecycle: [NSObjectProtocol] = []

    /// True when the app has been in the background for at least the auto-lock preset.
    nonisolated static func autoLockPassed(backgroundedAt: Date?, now: Date, minutes: Int) -> Bool {
        guard let b = backgroundedAt else { return false }
        return now.timeIntervalSince(b) >= Double(minutes) * 60
    }

    var autoLockDue: Bool { Self.autoLockPassed(backgroundedAt: backgroundedAt, now: Date(), minutes: Prefs.autoLockMin) }

    /// True when a vault change at `revision` is news: unknown vault, or above what the item cache holds.
    func liveIsNewer(vault: String, revision: UInt64?) async -> Bool {
        guard stage == .unlocked, !localUnlocked else { return false }
        guard vaults.contains(where: { $0.id == vault }) else { return true }
        guard let revision else { return true }
        if let r = shownRevision, r.vault == vault { return revision > r.revision }
        let s = session
        let have = await Task.detached { ItemCache.load(session: s, vaultId: vault)?.revision }.value
        return revision > (have ?? 0)
    }

    nonisolated static var apiBase: String {
        // Release reads only the Info.plist value the build setting wrote; the environment is a Debug convenience.
        #if DEBUG
        if let env = ProcessInfo.processInfo.environment["BB_API_BASE"] { return env }
        #endif
        return (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
    }

    init() {
        fetch = URLSessionFetch(base: Self.apiBase)
        session = PassSession.signedOut(fetch: fetch)
        RestoreStore.recoverAtLaunch()   // a killed restore is put right before anything looks for the vault
        AttachmentFiles.discardAll()   // a killed app left its opened attachments
        if store.hasAccount {
            email = store.email ?? ""; faceIdEnabled = store.faceIdEnabled; sessionEnded = store.sessionEnded
            // An offline vault made beside a kept account whose session ended is the one in use.
            stage = sessionEnded && localExists(storage: GroupStorage.shared) ? .localLocked : .locked
        }
        else if localExists(storage: GroupStorage.shared) { stage = .localLocked }
        if store.accountMissing { ItemCache.clear() }   // no account on this iPhone: no item cache either, whichever path removed the account
        let nc = NotificationCenter.default
        lifecycle = [
            nc.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgroundedAt = Date() }
            },
            nc.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgroundedAt = nil }
            },
        ]
        plans.start()
        AutoFillStatus.shared.onTurnedOn = { [weak self] in await self?.writeIdentitiesOnForeground() }   // AutoFill switched on while Pass is open
        #if DEBUG
        applyDebugStage()
        PasskeyDebug.runSelfCheckIfRequested()   // po-i16
        if ProcessInfo.processInfo.environment["BB_DEBUG_INVITE_CHECK"] == "1" {
            let fails = InviteMap.selfCheck() + Self.stateCheck()
            try? (fails.isEmpty ? "invite-check: ok" : "invite-check: FAIL " + fails.joined(separator: "; ")).write(toFile: NSTemporaryDirectory() + "invite-check.txt", atomically: true, encoding: .utf8)
        }
        #endif
    }

    /// The `-BBDebugStage` name in Debug builds, nil in Release.
    var debugStageName: String? {
        #if DEBUG
        return debugStage
        #else
        return nil
        #endif
    }

    /// Face ID timing (milliseconds only, nothing else) for the launch measurement: `log show` on the simulator.
    nonisolated private static let timing = Logger(subsystem: "io.beebeeb.pass.timing", category: "faceid")

    func persistLinked(_ s: PassSession, email: String) throws {
        let device = store.deviceId
        try store.linkedEnable { try s.sealMasterKeySecret(secret: $0) }
        store.saveLinked(session: try s.sealSession(deviceId: device), email: email)
    }

    func run<T>(_ work: @escaping @Sendable () throws -> T) async -> T? {
        busy = true; error = nil
        defer { busy = false }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { failed(error); return nil }
    }

    func failed(_ e: Error) {
        lastFailure = Self.raw(e)
        let m = Self.message(e)
        let ended = readOnly && m == Self.offlineCopy || sessionEnded && stage == .unlocked && lastFailure.contains("http 401")
        error = ended ? Self.sessionEndedCopy : m
    }

    /// What an unlock read ahead, off the main actor: the vault list and the first vault's list from the sealed cache.
    struct Preload: @unchecked Sendable {
        let vaults: [VaultInfo]
        /// The list is the server's own answer, not the copy on this iPhone.
        let live: Bool
        let shown: (vault: String, revision: UInt64, items: [VaultItem])?
    }

    /// Runs an unlock call of the account session off the main actor. The moment it succeeded, one background pass
    /// reads the vault list and opens the first vault's cached items, while the main actor switches to the tabs: the
    /// list is ready when the tabs are, with no hop back to a busy main thread in between. `nil` = the unlock failed
    /// (`error` is set). The pass makes no share or peer call, so `loadPeers()` still comes before any of those.
    func unlockSession(_ work: @escaping @Sendable () throws -> Void) async -> Task<Preload?, Never>? {
        busy = true; error = nil
        defer { busy = false }
        let s = session
        let pending = pendingLock   // an earlier lock of this session may still wait on the session mutex: it must land before this unlock, never after
        let unlock = Task.detached(priority: .userInitiated) { await pending?.value; try work() }
        let ahead = Task.detached(priority: .userInitiated) { () -> Preload? in
            guard (try? await unlock.value) != nil, let r = try? Self.accountVaults(s) else { return nil }
            guard let first = r.list.first, let c = ItemCache.load(session: s, vaultId: first.id) else { return Preload(vaults: r.list, live: r.live, shown: nil) }
            return Preload(vaults: r.list, live: r.live, shown: (first.id, c.revision, c.items))
        }
        do { try await unlock.value; return ahead }
        catch { failed(error); return nil }
    }

    /// The account's vault list: the server's, which is then kept sealed on this iPhone, or with no network the kept one.
    nonisolated static func accountVaults(_ s: PassSession) throws -> (list: [VaultInfo], live: Bool) {
        VaultRowsCache.load(into: s)
        let list = try Decode.vaults(try s.listVaults())
        let live = VaultRowsCache.save(from: s)
        if live { UnsavedLogins.flush(session: s, minGap: 300) }   // logins AutoFill could not save go in before the items are read
        return (list, live)
    }

    // MARK: ended session (pass-ios-launch 146)

    /// After an unlock failed: the server refused the stored session. A revoked device is wiped. Any other refusal (the
    /// session is over its 30 days, or was ended elsewhere) keeps the sealed key and the copies: `open`, the same unlock on
    /// another session, opens them read-only and the person is asked to sign in again. With no vault list kept here (the
    /// session ended before this version ever stored one) there is nothing to show: it goes to the sign-in.
    func openAfterRefusal(_ open: @escaping @Sendable (PassSession) throws -> Void) async {
        let refused = session
        guard refused.lockState() == "vault_closed" else { return }
        if lastFailure.contains("device_revoked") { await signOut(); return }
        store.markSessionEnded(); sessionEnded = true
        refused.signOut()
        let s = PassSession.signedOut(fetch: EndedSessionFetch())
        endedFrom = refused; session = s
        guard let ahead = await unlockSession({ try open(s) }) else { leaveReadOnly(); return }
        unlockWait = nil; faceIdFailed = false
        // Read before anything shows: an empty vault would look as if every password is gone.
        busy = true
        let kept = await ahead.value
        busy = false
        guard session === s else { return }   // locked meanwhile
        guard let kept, !kept.vaults.isEmpty else { signInForPasswords(); return }
        stage = .unlocked
        loadPeers()
        await loadVaults(ahead: ahead)
        askSignIn = stage == .unlocked
    }

    /// An ended session with nothing to show: to the sign-in, which says why.
    private func signInForPasswords() {
        lock(); signInAgain()
        error = Self.signInForPasswordsCopy
    }

    /// Drops the read-only session; the account session (signed out) takes its place for the next unlock or sign-in.
    private func leaveReadOnly() {
        askSignIn = false
        guard let back = endedFrom else { return }
        session = back; endedFrom = nil
    }

    /// A load of the open vault failed. An ended session with no vault on screen goes to the sign-in, whatever the reason (no
    /// network too): an empty vault would look as if every password is gone. Otherwise only a refusal counts: a revoked device
    /// is wiped; a session that ended now asks to sign in again and what is on screen stays. The next lock leads to PI-02d, and
    /// its unlock opens the copies. With no vault on screen yet it locks at once.
    private func loadFailedWhileOpen() async {
        guard stage == .unlocked, !localUnlocked, !readOnly else { return }
        let refused = lastFailure.contains("http 401")
        if refused, lastFailure.contains("device_revoked") { await signOut(); return }
        let known = store.sessionEnded
        if known, vaults.isEmpty { signInForPasswords(); return }
        guard refused else { return }
        error = nil
        live.stop()
        if !known { store.markSessionEnded(); sessionEnded = true }
        if vaults.isEmpty { lock(); return }
        if !known { askSignIn = true }
    }

    /// "Sign in" on PI-02d and in the read-only vault. The kept account stays until the new session is written.
    func signInAgain() {
        if stage == .unlocked { lock() }
        askSignIn = false; error = nil
        showSignIn = true; stage = .signedOut
        Task { await detectDrive() }
    }

    /// Leaving the sign-in screens: back to the kept account's lock screen, or to Welcome.
    func leaveSignIn() {
        error = nil; showSignIn = false
        if store.hasAccount { email = store.email ?? ""; stage = .locked }
    }

    /// Signed in again on the account whose sealed key is still here: the key opens with the typed password, or with the
    /// Face ID secret when the password was changed elsewhere, so nobody is asked for the 12 words. Core proves the key
    /// against the account; another account's opens nothing. When the kept account's address is not known, only the server's
    /// own proof counts (`addressKnown`); without it the 12 words are asked.
    private func reopenWithKeptKey() async -> Bool {
        let kept = store.email ?? ""
        guard store.hasAccount, kept.isEmpty || kept.caseInsensitiveCompare(email) == .orderedSame else { return false }
        let s = session, st = store, pw = password, device = store.deviceId, linked = store.signInKind == .drive, known = !kept.isEmpty
        func opens(_ work: @escaping @Sendable () throws -> Void) async -> Bool {
            await Task.detached(priority: .userInitiated) { (try? work()) != nil }.value
        }
        let reason = String(localized: "Unlock Pass", comment: "Reason shown in the system Face ID or passcode sheet")
        var open = false
        if let sealed = store.sealed { open = await opens { try s.unlockSealed(sealed: sealed, password: pw, addressKnown: known) } }
        if !open, let blob = store.sealedBio, let secret = (try? await store.faceIdSecret(reason: reason)).map(SecretBox.init) {
            defer { secret.wipe() }
            open = await opens { try s.unlockSealedSecret(sealed: blob, secret: secret.data, addressKnown: known) }
        }
        if !open, let blob = store.sealedLinked, case .secret(let d) = await store.linkedSecret(reason: reason) {
            let secret = SecretBox(d)
            defer { secret.wipe() }
            open = await opens { try s.unlockSealedSecret(sealed: blob, secret: secret.data, addressKnown: known) }
        }
        guard open, let (sealed, sealedSession) = await run({ (try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device)) }) else { return false }
        st.save(sealed: sealed, session: sealedSession, email: email, keyProved: true)
        password = ""; showSignIn = false
        biometryAvailable = KeyStore.biometryAvailable
        ensureKeyEntryLater(s)
        if linked { stage = .faceIdOffer } else { await finishOffer() }   // a linked account had Face ID only: offer it beside the password
        return true
    }

    nonisolated private static let keyLog = Logger(subsystem: "io.beebeeb.pass", category: "keyentry")

    /// pass-ios-launch 64: writes or completes the Beebeeb Pass entry (62), off the main actor. Silent on success; a failure is one
    /// debug-log line (the error text, never the words) and never blocks anything. A password the person typed is never written
    /// So there is no way to pass one here; nil leaves a password the entry already has as it is. A vault that
    /// had no entry shows it in the list at once.
    func ensureKeyEntry(_ s: PassSession, words: String? = nil) async {
        if let words { typedWords = words }
        let typed = typedWords
        let made: Bool? = await Task.detached(priority: .utility) {
            do {
                // Travel mode hides every vault that is not marked safe: the entry would be made a second time, words and
                // all, in one that stays visible at the border.
                if try !s.isLocal(), try Self.travelling(s) { Self.keyLog.notice("key entry left alone: travel mode"); return nil }
                let had = (try? s.keyEntry()) != nil
                do { _ = try s.ensureKeyEntry(words: typed, accountPassword: nil) }
                catch PassFfiError.MasterKeyMismatch where typed != nil {
                    Self.keyLog.error("the typed words are not of this key, dropped")
                    _ = try s.ensureKeyEntry(words: nil, accountPassword: nil)
                }
                return !had
            } catch {
                Self.keyLog.error("key entry not written: \(Self.message(error), privacy: .public)")
                return nil
            }
        }.value
        guard let made else {   // the typed words stay for a later vault load
            let wait: TimeInterval = entryRetry.map { $0.wait == 60 ? 300 : 900 } ?? 60
            if typedWords != nil { entryRetry = (Date().addingTimeInterval(wait), wait, plans.delivered) }
            return
        }
        if typedWords == typed { typedWords = nil }
        if made, stage == .unlocked, session === s { await loadItems() }
    }

    /// The same, started and not awaited (after the list is shown).
    func ensureKeyEntryLater(_ s: PassSession, words: String? = nil) {
        Task { await ensureKeyEntry(s, words: words) }
    }

    nonisolated private static func raw(_ e: Error) -> String {
        switch e {
        case PassFfiError.Failed(let m): return m
        case FetchError.Network(let m): return m
        default: return "\(e)"
        }
    }

    nonisolated static var offlineCopy: String { String(localized: "You're offline. Check your connection and try again.") }
    /// Title of the notice on the sign-in screen when an ended session has no vault list on this iPhone to open.
    nonisolated static var signInForPasswordsCopy: String { String(localized: "Sign in to get your passwords back") }
    /// Any sync or write on an ended session (`EndedSessionFetch`).
    nonisolated static var sessionEndedCopy: String { String(localized: "You were signed out. Sign in to sync and make changes.") }

    nonisolated static func message(_ e: Error) -> String {
        if case PassFfiError.Conflict = e { return conflictCopy }
        let raw = Self.raw(e)
        if raw.contains(EndedSessionFetch.code) { return sessionEndedCopy }
        if raw.contains("unknown vault") { return SharedGate.vaultGone }
        if raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") {
            return String(localized: "Wrong email or password.")
        }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return offlineCopy
        }
        if raw.contains("invalid recovery phrase") { return String(localized: "These words don't match your master key. Check them against what you saved.") }
        if raw.contains("wrong_words") { return String(localized: "These words don't match your master key. Check them against what you saved.") }
        if raw.contains("code") && (raw.contains("invalid") || raw.contains("expired") || raw.contains("wrong")) {
            return String(localized: "That code is wrong or expired. Check it or ask for a new one.")
        }
        if raw.contains("key_binding_missing") { return String(localized: "Sign in with your password once on this device, then try again.") }
        // With an account on this iPhone its plan ended: that vault is synced and does not "stay offline".
        if raw.contains("pass_not_enabled") { return KeyStore().hasAccount ? AppModel.planExpiredCopy : AppModel.syncNeedsPlanCopy }
        if raw.contains("rate_limited") { return String(localized: "Too many tries. Wait a moment and try again.") }
        return calm(raw)
    }

    /// A real clash of the same field on two devices (the merging save could not combine the edits).
    nonisolated static var conflictCopy: String { String(localized: "This item was changed on another device too. Your edit is kept; check it and save again.") }

    /// Pass sync is a paid plan or trial only: no price, no purchase link, no web link.
    nonisolated static var syncNeedsPlanCopy: String { String(localized: "Sync comes with a Beebeeb plan. Your vault stays offline on this iPhone.") }

    /// Signed-in account whose plan ended: no "stays offline" (the vault is still synced, only writes are refused).
    nonisolated static var planExpiredCopy: String { String(localized: "Your Beebeeb plan has ended. Choose a plan to keep syncing.") }

    /// The refusal copy on a signed-in synced account (not the offline vault, not the Turn-on-sync flow) means: show the paywall.
    nonisolated static func refusesPlan(_ error: String?, stage: Stage, local: Bool) -> Bool {
        (error == syncNeedsPlanCopy || error == planExpiredCopy) && stage == .unlocked && !local
    }

    /// Raw core or server text ("http 409: {...}", "bad format ...") never reaches the person.
    nonisolated static func calm(_ raw: String) -> String {
        let r = raw.lowercased()
        let technical = ["http ", "{", "}", "bad format", "peer_key", "invite_not", "status ", "error domain", "0x", "::", "exception"]
        if raw.isEmpty || technical.contains(where: { r.contains($0) }) { return String(localized: "Something went wrong. Nothing was changed. Try again in a moment.") }
        return raw
    }

    // MARK: sign-in

    func signIn(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }) else { return }
        self.email = email; self.password = password
        if r == .secondFactor { stage = .secondFactor; return }
        await enterRecovery()
    }

    func verifySecondFactor(_ code: String) async {
        let s = session
        guard await run({ try s.verifySecondFactor(code: code) }) != nil else { return }
        if wantsLink { wantsLink = false; stage = .signedOut; await beginLink(); return }
        await enterRecovery()
    }

    /// Signed in, keys not here yet. An account with no plan sees the paywall first (journey map B: Choose a plan -> paywall,
    /// keys only after a plan or offline is chosen); the plan call needs the session only, not the keys.
    /// When this iPhone still holds the account's sealed key (its session had ended), the vault opens at once.
    func enterRecovery() async {
        if await reopenWithKeptKey() { return }
        let s = session
        let j = try? await Task.detached { try s.applePlanState() }.value
        planGate = Self.noPlan(j)
        stage = .recovery
    }

    /// True only when the server says the account has no plan; an unreadable answer keeps the old order (keys, then the refusal paywall).
    nonisolated static func noPlan(_ json: String?) -> Bool {
        guard let j = json, let p = PlanState.parse(j) else { return false }
        return p.plan == "none" || p.plan.isEmpty
    }

    // MARK: Face ID

    /// PI-01d "Turn on Face ID": a random secret behind biometryCurrentSet seals a second master-key blob (no Argon2id).
    func enableFaceID() async {
        let s = session, st = store
        let ok: Bool? = await run {
            try st.enableFaceID { try s.sealMasterKeySecret(secret: $0) }
            return true
        }
        faceIdEnabled = ok != nil && store.faceIdEnabled
        // Only the first-run offer moves on to the AutoFill offer; turned on from Settings the person stays there.
        if ok != nil, stage == .faceIdOffer { endFaceIdOffer() }
    }

    /// Account Face ID offer done (on, skipped or unavailable): the AutoFill offer is next.
    func endFaceIdOffer() { error = nil; stage = .autofillOffer }

    func finishOffer() async {
        error = nil
        stage = .unlocked
        loadPeers()
        await loadVaults()
    }

    func disableFaceID() { store.disableFaceID(); faceIdEnabled = false }

    /// PI-02 / 02b: Face ID unlock. A miss leaves the screen locked with the password fallback.
    func unlockWithFaceID() async {
        guard faceIdEnabled, !busy, let sealedBio = store.sealedBio, let sealedSession = store.sealedSession else { return }
        let secret: SecretBox
        do { secret = SecretBox(try await store.faceIdSecret(reason: "Unlock Pass")) }
        catch KeyStore.BioError.gone { disableFaceID(); error = "Face ID changed on this iPhone. Use your password."; return }
        catch { faceIdFailed = true; return }
        defer { secret.wipe() }
        faceIdFailed = false
        let matchedAt = Date()
        Signpost.begin("unlock-to-list")
        let s = session, device = store.deviceId, st = store
        let open: @Sendable (PassSession) throws -> Void = { try st.unlockWithSecret($0, slot: .bio, sealed: sealedBio, secret: secret.data, sealedSession: sealedSession, deviceId: device) }
        guard let ahead = await unlockSession({ try open(s) }) else { await openAfterRefusal(open); return }
        stage = .unlocked
        #if DEBUG
        Self.timing.notice("faceid_to_unlocked_ms=\(Int(Date().timeIntervalSince(matchedAt) * 1000))")
        #endif
        loadPeers()
        await loadVaults(ahead: ahead)
        ensureKeyEntryLater(s)
        #if DEBUG
        Self.timing.notice("faceid_to_loaded_ms=\(Int(Date().timeIntervalSince(matchedAt) * 1000))")
        #endif
    }

    // MARK: peer pins (core's peer store, sealed under the master key, kept in the keychain)

    /// After unlock, before invites/finish: puts the saved pins back into core's store.
    func loadPeers() {
        PeerPersist.load(blob: store.peers.flatMap { String(data: $0, encoding: .utf8) }, into: session.peersLoad)
    }

    /// After accept and finish (and any call that pins): saves the sealed pins when core says they changed.
    func savePeersIfDirty() {
        let s = session, st = store
        PeerPersist.save(dirty: s.peersDirty, blob: s.peersBlob, write: { st.savePeers(Data($0.utf8)) }, saved: s.peersSaved)
    }

    // MARK: lock

    /// Go offline: the copy has begun. The core holds the session until it ends, so a lock in the middle would leave the
    /// app on the lock screen of an account the copy then takes off this iPhone. It waits for `offlineCopyEnded`.
    func offlineCopyBegan() { copyingOffline = true }

    /// The copy failed, or the app is on the offline vault: a lock that came meanwhile happens now.
    func offlineCopyEnded() {
        copyingOffline = false
        if lockAfterCopy { lockAfterCopy = false; lock() }
    }

    func lock() {
        if copyingOffline { lockAfterCopy = true; return }
        PasskeyIdentities.invalidate()   // pa-112: a sync in flight must not write after this lock; the identities stay (Guus 2026-11-27)
        // The UI locks at once; the core lock may queue behind a network pull that holds the session mutex, so it runs off main.
        let locking = session, before = pendingLock
        pendingLock = Task.detached(priority: .userInitiated) { await before?.value; locking.lock() }
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []; typedWords = nil
        VaultIndex.shared.clear(); HealthStore.shared.clear(); RecentUse.shared.clear()   // no decrypted item outlives a lock
        LastFill.clear()
        shownRevision = nil
        live.stop()
        faceIdFailed = false
        if localUnlocked {
            // Offline vault: drop the session so no key stays in memory; PI-O04 opens a fresh one.
            session = PassSession.signedOut(fetch: fetch)
            localUnlocked = false
            stage = .localLocked
        } else {
            leaveReadOnly()
            stage = .locked
        }
    }

    func unlock(password: String) async {
        guard let sealed = store.sealed, let sealedSession = store.sealedSession else { stage = .signedOut; return }
        let s = session, device = store.deviceId
        Signpost.begin("unlock-to-list")
        let open: @Sendable (PassSession) throws -> Void = { try $0.unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: device) }
        guard let ahead = await unlockSession({ try open(s) }) else {
            let a = session.attemptState()
            if a.waitUntilMs > 0 { unlockWait = Date(timeIntervalSince1970: Double(a.waitUntilMs) / 1000) }
            await openAfterRefusal(open)
            return
        }
        unlockWait = nil
        faceIdFailed = false
        stage = .unlocked
        loadPeers()
        await loadVaults(ahead: ahead)
        ensureKeyEntryLater(s)
    }

    // MARK: vault

    /// `afterLocalCreate`: the offline create loads its new vault while the stage is still a setup step (canLoadVaults stays unlocked-only).
    /// `ahead`: what the unlock is already reading (`unlockSession`); without it, or when it failed, the list is read here.
    func loadVaults(afterLocalCreate: Bool = false, ahead: Task<Preload?, Never>? = nil) async {
        await Perf.time("loadVaults") { await loadVaultsInner(afterLocalCreate: afterLocalCreate, ahead: ahead) }
    }

    private func loadVaultsInner(afterLocalCreate: Bool, ahead: Task<Preload?, Never>?) async {
        let s = session, tick = shareTick   // before anything of this load: a share refresh that ends after this point counts
        // A foreground reload can land on a session that just auto-locked: do nothing, so Face ID's prompt is not blocked.
        guard afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        var pre: Preload?
        if let ahead { busy = true; pre = await ahead.value; busy = false }
        guard session === s else { return }
        let list: [VaultInfo]
        if let pre { list = pre.vaults; if pre.live { sessionWorks() } }
        else if localUnlocked || afterLocalCreate {
            guard let json = await run({ try s.listVaults() }), let l = try? Decode.vaults(json) else { return }
            list = l
        } else {
            guard let r = await run({ try Self.accountVaults(s) }) else { await loadFailedWhileOpen(); return }
            list = r.list; if r.live { sessionWorks() }
        }
        guard afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        var list2 = list, first = false
        if list2.isEmpty && !localUnlocked && !readOnly {
            if let made = await firstVault(s) { list2 = made; first = !made.isEmpty }
            guard session === s, afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        }
        vaults = list2
        if let sel = selected, !list2.contains(where: { $0.id == sel.id }) {
            selected = nil; items = []
            leftMarker = Self.leftMarker(vanished: sel, shared: sharedVaultIds)
        }
        if selected == nil && leftMarker == nil { selected = list2.first }
        await loadItems(listed: list2, preloaded: pre?.shown, sharesSince: tick)
        // Now there is a vault for the entry Beebeeb Pass: at the sign-in there was none, or the words came from a recovery.
        if first { entryRetry = nil }
        let due = typedWords != nil && !list2.isEmpty && (entryRetry.map { $0.at <= Date() || $0.bought != plans.delivered } ?? true)
        if first || due { ensureKeyEntryLater(s) }
    }

    /// A new account owns no vault: creates "Personal" (as desktop does) and returns the list with it. Never over an empty
    /// list caused by travel mode, and never when the travel state is unknown. The load of the sign-in and the refresh at
    /// the opening of the live socket can both find the list empty: the second waits for the first, and a load that comes
    /// after it reads the list again before it creates anything.
    private func firstVault(_ s: PassSession) async -> [VaultInfo]? {
        while let making = makingFirstVault, making.session === s {
            if let made = await making.task.value { return made }
            if makingFirstVault?.task == making.task { makingFirstVault = nil }
            guard session === s, Self.canLoadVaults(stage: stage) else { return nil }   // that one failed: this load tries once itself
        }
        let task = Task { () -> [VaultInfo]? in
            let travelling = await Task.detached { try? Self.travelling(s) }.value
            guard travelling == false, let now = await run({ try s.listVaults() }), let list = try? Decode.vaults(now) else { return nil }
            guard list.isEmpty else { return list }
            guard await run({ try s.createVault(name: "Personal", icon: "") }) != nil,
                  let after = await run({ try s.listVaults() }) else { return nil }
            return try? Decode.vaults(after)
        }
        makingFirstVault = (s, task)
        let made = await task.value
        if makingFirstVault?.task == task { makingFirstVault = nil }
        return made
    }

    /// A server without the settings route (404) has no travel mode; any other failure is thrown: the state is not known.
    nonisolated private static func travelling(_ s: PassSession) throws -> Bool {
        do { return try s.travelState() } catch where "\(error)".contains("404") { return false }
    }

    /// The server answered on the stored session: an earlier refusal no longer counts.
    private func sessionWorks() {
        guard sessionEnded else { return }
        store.clearSessionEnded(); sessionEnded = false
    }

    /// "You left this vault" only for a vault that was shared with this account; any other vanished vault (hidden by travel mode) gives no marker.
    nonisolated static func leftMarker(vanished: VaultInfo, shared: Set<String>) -> VaultInfo? {
        shared.contains(vanished.id) ? vanished : nil
    }

    /// A reload only runs on an unlocked session; on a locked one it would set busy and a raw "locked" error.
    nonisolated static func canLoadVaults(stage: Stage) -> Bool { stage == .unlocked }

    func loadItems() async { await Perf.time("loadItems") { await loadItems(listed: nil, preloaded: nil) } }

    /// Shows the selected vault's list. With nothing of that vault on screen, the list comes first from the sealed
    /// cache (`ItemCache`); then only the rows since its revision are pulled. Opening, decoding and sorting run off the
    /// main actor. `listed`: the vault list `loadVaults` just read, so the identity write does not list again.
    /// `preloaded`: the cached list the unlock already opened.
    private func loadItems(listed: [VaultInfo]?, preloaded: (vault: String, revision: UInt64, items: [VaultItem])?, sharesSince: Int? = nil) async {
        // No vault selected (left or revoked): its logins leave QuickType at once.
        guard let v = selected else { items = []; shownRevision = nil; writeIdentities(loaded: [:], listed: listed, sharesSince: sharesSince); return }
        let s = session, vid = v.id, cached = !localUnlocked   // the offline vault's store is already on this iPhone
        var shown: (revision: UInt64, items: [VaultItem])?
        if let r = shownRevision, r.vault == vid, items.first?.vaultId == vid { shown = (r.revision, items) }
        else if cached, let p = preloaded, p.vault == vid {
            shown = (p.revision, p.items)
            items = p.items; shownRevision = (vid, p.revision)
        } else if cached {
            shown = await Task.detached(priority: .userInitiated) { ItemCache.load(session: s, vaultId: vid) }.value
            guard selected?.id == vid, session === s else { return }
            if let shown { items = shown.items; shownRevision = (vid, shown.revision) }
        }
        let base = shown
        let pulled: ItemCache.Pulled? = await run {
            cached ? try ItemCache.pull(session: s, vaultId: vid, shown: base) : try ItemCache.full(session: s, vaultId: vid, cache: false)
        }
        guard let p = pulled else { await loadFailedWhileOpen(); return }
        guard selected?.id == vid, session === s else { return }
        if p.changed { items = p.items }
        shownRevision = cached ? (vid, p.revision) : nil
        Task.detached(priority: .utility) { p.persist() }
        writeIdentities(loaded: [vid: p.items], listed: listed, sharesSince: sharesSince)   // po-i16: after unlock and every save/delete
        Task { await VaultIndex.shared.refresh(app: self) }   // every vault for Home, Vaults, Search; after the list, never before it
    }

    /// The QuickType identities, from the list just loaded: no second pull of the vault on screen. The other vaults come
    /// from their cache plus the rows since. After a vault load (`sharesSince`, the share marker when that load began)
    /// it waits for the ShareModel.refresh the list view starts, so that refresh never queues behind this on the session.
    private func writeIdentities(loaded: [String: [VaultItem]], listed: [VaultInfo]?, sharesSince: Int? = nil) {
        Task { await identityWrite(loaded: loaded, listed: listed, sharesSince: sharesSince) }
    }

    private func identityWrite(loaded: [String: [VaultItem]], listed: [VaultInfo]?, sharesSince: Int? = nil) async {
        let s = session, cached = !localUnlocked
        await PasskeyIdentities.write(session: s) { [weak self] in
            if let tick = sharesSince { await self?.sharesRefreshed(since: tick) }
            return try await Task.detached(priority: .utility) {
                var all: [VaultItem] = []
                // Not after a vault load: the vault list is read fresh, so a left vault's logins drop out.
                for v in try listed ?? Decode.vaults(try s.listVaults()) {
                    if let have = loaded[v.id] { all += have; continue }
                    let p = cached ? try ItemCache.pull(session: s, vaultId: v.id, shown: nil) : try ItemCache.full(session: s, vaultId: v.id, cache: false)
                    p.persist()
                    all += p.items
                }
                return all
            }.value
        }
    }

    /// Returns once ShareModel.refresh wrote `sharedVaultIds` after `tick`, or after 3 seconds.
    private func sharesRefreshed(since tick: Int) async {
        for _ in 0..<60 where shareTick == tick { try? await Task.sleep(nanoseconds: 50_000_000) }
    }

    /// Every return to the foreground (App.swift, after `AutoFillStatus.refresh()`): writes the identities when unlocked and
    /// AutoFill is on. iOS may have changed the store while Pass was away.
    func writeIdentitiesOnForeground() async {
        guard stage == .unlocked, AutoFillStatus.shared.isOn else { return }
        await identityWrite(loaded: [:], listed: nil)
    }

    /// After a background sync (silent push) moved the cache: rewrites the identities from it. The sealed copy was just
    /// persisted, so this reads no second full pull. Does nothing when locked or AutoFill is off.
    func writeIdentitiesAfterSync() async {
        guard stage == .unlocked, AutoFillStatus.shared.isOn else { return }
        await identityWrite(loaded: [:], listed: nil)
    }

    func totp(_ secret: String) -> TotpState? {
        try? totpState(secretOrUri: secret, unixSecs: UInt64(Date().timeIntervalSince1970))
    }

    // MARK: sign-out

    func signOut() async {
        if localUnlocked { lock(); return }   // an offline vault has no account to sign out of
        linkTask?.cancel(); wantsLink = false; link = nil; typedWords = nil
        live.stop()
        let f = fetch
        if store.sessionEnded, store.hasAccount, [.signedOut, .secondFactor, .recovery].contains(stage) {
            // Backing out of the sign-in after an ended session: only the new, half-done sign-in ends. The kept account stays.
            _ = await run({ f.revoke(); return true })
            session.signOut()
            password = ""; planGate = false; driveCard = nil; continueState = .idle
            leaveSignIn()
            return
        }
        await PushSync.shared.signingOut(fetch: f, bearer: f.currentToken)   // before the revoke: the delete needs the bearer
        _ = await run({ f.revoke(); return true })
        await pendingLock?.value
        await PasskeyIdentities.clear()   // po-i16
        ItemCache.clear()
        LoginUsage.removeAll()
        LastFill.clear()
        leaveReadOnly()
        session.signOut()
        store.wipe()
        VaultRowsCache.clear()
        AttachmentFiles.discardAll()
        sessionEnded = false
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []; password = ""; email = ""
        VaultIndex.shared.clear(); HealthStore.shared.clear(); RecentUse.shared.clear()
        shownRevision = nil
        SharedGate.invites = 0
        faceIdEnabled = false; faceIdFailed = false
        showSignIn = true
        planGate = false
        stage = .signedOut
        await detectDrive()   // Drive may still be signed in: show the "Continue as" card without a relaunch
    }
}
