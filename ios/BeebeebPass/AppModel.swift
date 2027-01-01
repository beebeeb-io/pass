import BeebeebWide
import Combine
import CryptoKit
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
            if oldValue == .unlocked, stage != .unlocked { choosingPlan = false; paywallSheets = []; if paywallSheet != nil { paywallSheet = nil }; goingOffline = false }   // the sheets went with the tabs
            if oldValue != .signedOut, stage == .signedOut { PassAccessStore.follow(false) }
            // The root's paywall is not on the tabs: it would stay above the lock screen, and its text would show there.
            if oldValue == .unlocked, stage != .unlocked, planRefused { planRefused = false; if error == Self.planExpiredCopy { error = nil } }
            if stage == .signedOut { importCut = false }
            sayImportCut()
        }
    }
    /// A lock stopped an import: its page went with the tabs, so they say it once they are there again.
    private var importCut = false
    func importStopped() {
        guard stage != .signedOut else { return }
        importCut = true; sayImportCut()
    }
    private func sayImportCut() {
        guard importCut, stage == .unlocked else { return }
        importCut = false
        actionFailed = String(localized: "Pass locked before the import was done. Import again to add the rest.")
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
    /// The typed password that did not open the sealed key is being checked with the server: a sign-in in the
    /// session, and the new key sealed under it once the key copy opens. While set, Back keeps the kept account.
    var unlockSignIn: String?
    /// Kept while that check runs, so a second Unlock does not start a second check.
    var unlockChecking = false
    /// The new session `finishUnlockSignIn` works on: a lock meanwhile ends it, and the next unlock gets one of its own.
    private var finishingUnlock: PassSession?
    /// Where the password check of the lock screen goes instead of the server (tests).
    var unlockFetch: (any HttpFetch)?
    /// Which check on the lock screen runs: one that was given up says nothing about the next, also with the same password.
    private var unlockTry = 0
    @Published var busy = false
    /// Why an action from a row or a menu (delete, favorite) did not happen; the tabs show it (`tell`).
    @Published var actionFailed: String?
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
    func showPlanPaywall() {
        if choosingPlan { return }
        if let sheet = paywallSheets.last { paywallSheet = sheet } else { planRefused = true }
    }
    /// Go offline is on screen: the full-screen flow over the tabs while the account leaves this iPhone.
    @Published var goingOffline = false
    /// A copy of every vault is being read into this iPhone (`copyEverything`).
    var copying = false
    /// When the plan was last asked (`askPlan`): a refusal from the request thread asks no more than once a minute.
    var planAsked = Date.distantPast
    var accessBag: Set<AnyCancellable> = []
    /// Signed in with email and password on an account with no plan: the paywall (with Use offline) comes before the key restore.
    @Published var planGate = false
    @Published var email = ""
    @Published var items: [VaultItem] = []
    @Published var vaults: [VaultInfo] = []
    @Published var selected: VaultInfo? {
        // Picking a vault clears the "left" marker. The marker is set only by leaveVault or by a vanished shared vault.
        didSet { if selected != nil { leftMarker = nil } }
    }
    /// The vault the person opened or picked, by id. `selected` also changes by itself, when its vault goes or an item is opened.
    var pickedVaultId: String?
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
    /// The empty twin "Personal" check ran since the last unlock (`dropTwinIfListed`).
    private var twinChecked = false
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
    /// The card of the running or last try. What a try ends in is told about this one, also when `driveCard` changed.
    @Published var continuing: DriveCard?
    /// The number of the running or last try: what an earlier question still answers is not used.
    var continueTry = 0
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

    /// Another session: a call that still runs on the old one no longer keeps the screen busy (`run`, `unlockSession`).
    var session: PassSession { didSet { if session !== oldValue { busy = false; freshening = nil; indexing = nil; identityMark = nil } } }
    /// One background refresh (`freshen`): its session, when it began (for 2 s after), the pass it runs and whether that still runs.
    /// Every lock counts: what began before one does not touch `busy` after it.
    private(set) var lockCount = 0
    /// The last load of the vaults had the server's own answer.
    private var listLive = false
    private var freshening: (session: PassSession, started: Date, task: Task<Void, Never>, running: Bool)?
    /// The index refresh `loadItems` started; a freshen waits for it.
    private var indexing: Task<Void, Never>?
    /// The "vault:revision" mark of the vaults QuickType was last written from: the same mark writes nothing.
    private var identityMark: String?
    /// The off-main `session.lock()` of the latest `lock()`. Unlock and sign-out wait for it, so a late lock can never hit a fresh unlock.
    var pendingLock: Task<Void, Never>?
    private var copyingOffline = false, lockAfterCopy = false   // see offlineCopyBegan
    @Published var signUpStep: SignUpStep = .email
    @Published var recoveryPhrase: [String] = []
    @Published var challenge: [Int] = []
    @Published var minPassword = 12
    @Published var codeLength = 6
    @Published var resent = false
    var localUnlocked = false { didSet { if localUnlocked != oldValue { AttachmentFiles.discardAll() }; PassAccessStore.openLocal(localUnlocked) } }
    @Published var link: LinkInfo?          // PI-A07..A10, shown by SignInView while set
    var linkTask: Task<Void, Never>?
    var wantsLink = false           // second factor in the middle of an other-device sign-in
    var signUp: PassSignUp?
    var finished: PassSession?   // account created by core finish; only the local seal may be retried
    var termsDone = false
    let fetch: URLSessionFetch
    var password = ""
    /// The password just typed, for the account's key copy (`ensurePasswordCopyLater`): that call holds the session, so it waits
    /// until the vault is open (`finishOffer`).
    var copyPassword: (session: PassSession, password: String)?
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
            access.reload()
            PassAccessStore.follow(true)
            accessChanged()
            live.start()
            Task { await plans.deliverUnfinished() }
            PushSync.shared.accountUnlocked(self)
            Task { await askPlan() }
        case .stop:
            live.stop()
            PassAccessStore.follow(false)
        }
    }

    /// When the app last went to the background (nil while in the foreground). The silent-push refresh checks the
    /// auto-lock deadline against it: the in-memory key is not used past that deadline.
    var backgroundedAt: Date?
    /// The same moment while the app is coming back but was not active yet. Leaving again before that does not start the time over.
    private var comingBackFrom: Date?
    /// True when the return from the background must lock first: the cover stays up until the lock screen stands.
    private(set) var lockOnReturn = false
    /// Pass was locked while the app was in the background (a silent push does that): the return keeps the cover too.
    private var lockedInBackground = false
    private var lifecycle: [NSObjectProtocol] = []

    /// True when the app has been in the background for at least the auto-lock preset.
    nonisolated static func autoLockPassed(backgroundedAt: Date?, now: Date, minutes: Int) -> Bool {
        guard let b = backgroundedAt else { return false }
        return now.timeIntervalSince(b) >= Double(minutes) * 60
    }

    var autoLockDue: Bool { Self.autoLockPassed(backgroundedAt: backgroundedAt, now: Date(), minutes: Prefs.autoLockMin) }

    /// True when a vault change at `revision` is news: unknown vault, or above what is held.
    func liveIsNewer(vault: String, revision: UInt64?) async -> Bool {
        guard stage == .unlocked, !localUnlocked else { return false }
        guard vaults.contains(where: { $0.id == vault }) else { return true }
        guard let revision else { return true }
        if let r = shownRevision, r.vault == vault { return revision > r.revision }
        // The revision the index holds, else the one in the copy on this iPhone: no vault is opened for a number.
        let have: UInt64
        if let r = VaultIndex.shared.revisions[vault] { have = r }
        else { have = await Task.detached { ItemCache.revision(vaultId: vault) }.value ?? 0 }
        return revision > have
    }

    nonisolated static var apiBase: String {
        // Release reads only the Info.plist value the build setting wrote; the environment is a Debug convenience.
        #if DEBUG
        if let env = ProcessInfo.processInfo.environment["BB_API_BASE"] { return env }
        #endif
        return (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
    }

    init() {
        KeyStore.accountGone = { SharedCardKeeper.withdraw() }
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
        if store.accountMissing {   // no account on this iPhone: no item cache and no card for our other apps either, whichever path removed the account
            ItemCache.clear(); VaultRowsCache.clear(); TrashWatchFile.forget([.account])
            SharedCardKeeper.withdraw()
        } else if store.sessionEnded || !store.opensWithDevice { SharedCardKeeper.withdraw() }
        let nc = NotificationCenter.default
        lifecycle = [
            nc.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.backgroundedAt = self.comingBackFrom ?? Date(); self.comingBackFrom = nil
                }
            },
            nc.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.comingBackFrom = nil }
            },
            nc.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    if let self { self.lockOnReturn = self.lockedInBackground || self.stage == .unlocked && self.autoLockDue }   // before backgroundedAt is cleared: the decision is still there
                    self?.comingBackFrom = self?.backgroundedAt
                    self?.backgroundedAt = nil
                    guard let self, self.stage == .unlocked, !self.localUnlocked, !self.readOnly else { return }
                    self.access.reload()   // AutoFill may have heard something
                    Task { await self.askPlan() }
                }
            },
        ]
        startAccess()
        plans.start()
        _ = RatingAsk.installedDate()   // the day Pass was first started, for the rating question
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
        store.saveLinked(session: try s.sealSession(deviceId: device), email: email, keepCopies: Self.opensKeptRows(s))
    }

    func run<T>(_ work: @escaping @Sendable () throws -> T, quiet: Bool = false) async -> T? {
        let s = session, n = lockCount
        if !quiet { busy = true }
        error = nil
        defer { if !quiet, session === s, n == lockCount { busy = false } }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch { if session === s { failed(error) }; return nil }   // signed out or gone back meanwhile: not that screen's error
    }

    /// `run` for a load that reaches the server: in offline a refusal only updates the state (no error, the list on screen stays).
    /// `quiet`: a background load does not make the screen busy.
    private func runLoad<T>(_ work: @escaping @Sendable () throws -> T, quiet: Bool = false) async -> T? {
        let keep = error == Self.planExpiredCopy, s = session, n = lockCount
        if !quiet { busy = true }
        if !keep { error = nil }
        defer { if !quiet, session === s, n == lockCount { busy = false } }
        do { return try await Task.detached(priority: .userInitiated, operation: work).value }
        catch {
            guard session === s else { return nil }
            if stage == .locked || stage == .signedOut || stage == .localLocked { return nil }   // the lock won: nothing is said
            let raw = Self.raw(error)
            if raw == "locked" || raw.hasSuffix(": locked") { lastFailure = raw; return nil }   // a read from before the last lock: nothing is said
            if planRefusalIn(message: Self.raw(error), known: PassKnown.load()?.state) == .offline {
                access.reload()
                lastFailure = Self.raw(error)
                return nil
            }
            failed(error); return nil
        }
    }

    /// From a call outside a load: only a 401 counts, and the open vault handles it as a load would.
    func refusedOutsideLoad(_ e: Error) async {
        guard Self.raw(e).contains("http 401") else { return }
        lastFailure = Self.raw(e)
        await loadFailedWhileOpen()
    }

    func failed(_ e: Error) {
        lastFailure = Self.raw(e)
        let m = Self.message(e)
        let ended = readOnly && m == Self.offlineCopy || sessionEnded && stage == .unlocked && lastFailure.contains("http 401")
        error = ended ? Self.sessionEndedCopy : m
    }

    /// What an unlock read ahead, off the main actor: the vault list and, from the sealed cache, the list of the vault that opens.
    struct Preload: @unchecked Sendable {
        let vaults: [VaultInfo]
        /// The list is the server's own answer, not the copy on this iPhone.
        let live: Bool
        let shown: (vault: String, revision: UInt64, items: [VaultItem])?
        /// From the copies kept on this iPhone, with no request: the server is asked right after it.
        var kept = false
    }

    /// Runs an unlock call of the account session off the main actor. The moment it succeeded, one background pass
    /// reads the vault list and opens the cached items of the vault that opens, while the main actor switches to the tabs: the
    /// list is ready when the tabs are, with no hop back to a busy main thread in between. `nil` = the unlock failed
    /// (`error` is set). The saved peer pins go back in with the unlock itself, before anything else reads or shares.
    func unlockSession(_ work: @escaping @Sendable () throws -> Void) async -> Task<Preload?, Never>? {
        PassAccessStore.follow(true)   // the list it reads ahead is not asked in offline either
        busy = true; error = nil
        let s = session, n = lockCount
        defer { if session === s, n == lockCount { busy = false } }
        let peers = store.peers.flatMap { String(data: $0, encoding: .utf8) }
        let pending = pendingLock   // an earlier lock of this session may still wait on the session mutex: it must land before this unlock, never after
        let net = fetch
        let quiet = !store.sessionEnded && PassKnown.load()?.state != .offline && (VaultRowsCache.rows() ?? []).contains { ItemCache.fileURL($0.id).map { FileManager.default.fileExists(atPath: $0.path) } == true }
        let unlock = Task.detached(priority: .userInitiated) {
            await pending?.value
            if quiet { try net.unlock { try work() } } else { try work() }
            PeerPersist.load(blob: peers, into: s.peersLoad)
        }
        let ahead = Task.detached(priority: .userInitiated) { () -> Preload? in
            guard (try? await unlock.value) != nil else { return nil }
            if quiet, let kept = net.unlock({ Self.keptVaults(s) }) { return kept }
            guard let r = try? Self.accountVaults(s) else { return nil }
            guard let first = Decode.firstVault(r.list), let c = ItemCache.load(session: s, vaultId: first.id) else { return Preload(vaults: r.list, live: r.live, shown: nil) }
            return Preload(vaults: r.list, live: r.live, shown: (first.id, c.revision, c.items))
        }
        do {
            try await unlock.value
            if n == lockCount { return ahead }
            // Locked while it opened (the auto-lock, on the way back to the app): that lock may have landed before the unlock did.
            lastFailure = "locked"
            if session === s { lock() }
            return nil
        } catch { if session === s { failed(error) }; return nil }
    }

    /// The account's vault list: the server's, which is then kept sealed on this iPhone, or with no network the kept one.
    nonisolated static func accountVaults(_ s: PassSession) throws -> (list: [VaultInfo], live: Bool) {
        s.setPassState(state: PassKnown.load()?.state)
        VaultRowsCache.load(into: s)
        let list = try Decode.vaults(try s.listVaults())
        let live = VaultRowsCache.save(from: s)
        if live { UnsavedLogins.flush(session: s, minGap: 300) }   // logins AutoFill could not save go in before the items are read
        if PassKnown.load()?.state == .offline, !PassAccessStore.readsOpen {
            let kept = Set(ItemCache.vaults())
            return (list.filter { kept.contains($0.id) }, live)
        }
        return (list, live)
    }

    /// The kept vault list and the copy of the vault that opens, with no request: nil when any of it is missing.
    nonisolated static func keptVaults(_ s: PassSession) -> Preload? {
        s.setPassState(state: PassKnown.load()?.state)
        VaultRowsCache.load(into: s)
        guard let json = try? s.listVaults(), let list = try? Decode.vaults(json), let first = Decode.firstVault(list),
              let c = ItemCache.load(session: s, vaultId: first.id) else { return nil }
        return Preload(vaults: list, live: false, shown: (first.id, c.revision, c.items), kept: true)
    }

    /// The person, or Pass itself, made a vault: logins that waited for one of their own go into it now, not at the next flush. In the background,
    /// nobody waits for it and a failure shows nothing: they keep waiting.
    func saveWaitingAfterNewVault() {
        let s = session
        Task {
            let wrote = await Task.detached { () -> Bool in
                let before = UnsavedLogins.ids()
                if before.isEmpty { return false }
                UnsavedLogins.flush(session: s, waits: true)
                return UnsavedLogins.ids() != before
            }.value
            if wrote, session === s, stage == .unlocked { await loadItems() }
        }
    }

    // MARK: ended session (pass-ios-launch 146)

    /// After an unlock failed: the server refused the stored session. A revoked device is wiped. Any other refusal (the
    /// session is over its 30 days, or was ended elsewhere) keeps the sealed key and the copies: `open`, the same unlock on
    /// another session, opens them read-only and the person is asked to sign in again. With no vault list kept here (the
    /// session ended before this version ever stored one) there is nothing to show: it goes to the sign-in.
    func openAfterRefusal(_ open: @escaping @Sendable (PassSession) throws -> Void) async {
        let refused = session
        guard refused.lockState() == "vault_closed" else { return }
        if lastFailure.contains("device_revoked") { await signedOutElsewhere(); return }
        store.markSessionEnded(); sessionEnded = true
        refused.signOut()
        let s = PassSession.signedOut(fetch: EndedSessionFetch())
        endedFrom = refused; session = s
        guard let ahead = await unlockSession({ try open(s) }) else { if session === s { leaveReadOnly() }; return }
        guard session === s else { return }   // signed out while it opened
        unlockWait = nil; faceIdFailed = false
        // Read before anything shows: an empty vault would look as if every password is gone.
        busy = true
        let kept = await ahead.value
        guard session === s else { return }   // locked meanwhile
        busy = false
        guard let kept, !kept.vaults.isEmpty else { signInForPasswords(); return }
        stage = .unlocked
        await loadVaults(ahead: ahead)
        askSignIn = stage == .unlocked
    }

    /// This iPhone was signed out from another device: it is emptied, and the sign-in says why.
    private func signedOutElsewhere() async {
        await signOut(saying: Self.signedOutElsewhereCopy)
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
        if refused, lastFailure.contains("device_revoked") { await signedOutElsewhere(); return }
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
        unlockSignIn = nil; unlockChecking = false
        showSignIn = true; stage = .signedOut
        Task { await detectAccount() }
    }

    /// Leaving the sign-in screens: back to the kept account's lock screen, or to Welcome.
    func leaveSignIn() {
        dropRunningSignIn()
        password = ""; copyPassword = nil
        unlockSignIn = nil; unlockChecking = false; unlockWait = nil
        error = nil; showSignIn = false
        if store.hasAccount { email = store.email ?? ""; stage = .locked }
    }

    /// A sign-in that still runs ends on the session it has: it opens nothing any more, and the server ends it too.
    func dropRunningSignIn() {
        let old = session, pending = pendingLock
        session = PassSession.signedOut(fetch: fetch); pendingLock = nil
        let bg = BackgroundWork.begin("pass-sign-in-left")
        Task.detached(priority: .userInitiated) {
            await pending?.value
            old.signOutRemote()
            await MainActor.run { BackgroundWork.end(bg) }
        }
    }

    /// Signed in again on the account whose sealed key is still here: the key opens with the typed password, or with the
    /// Face ID secret when the password was changed elsewhere, so nobody is asked for the 12 words. Core proves the key
    /// against the account; another account's opens nothing. True too when the person went back meanwhile: nothing to ask then. When the kept account's address is not known, only the server's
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
        guard session === s else { return true }
        if !open, let blob = store.sealedBio, let secret = (try? await store.faceIdSecret(reason: reason)).map(SecretBox.init) {
            defer { secret.wipe() }
            open = await opens { try s.unlockSealedSecret(sealed: blob, secret: secret.data, addressKnown: known) }
        }
        guard session === s else { return true }
        if !open, let blob = store.sealedLinked, case .secret(let d) = await store.linkedSecret(reason: reason) {
            let secret = SecretBox(d)
            defer { secret.wipe() }
            open = await opens { try s.unlockSealedSecret(sealed: blob, secret: secret.data, addressKnown: known) }
        }
        guard session === s else { return true }
        guard open, let (sealed, sealedSession) = await run({ (try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device)) }) else { return session !== s }
        guard session === s else { return true }
        st.save(sealed: sealed, session: sealedSession, email: email, keyProved: true)
        copyPassword = (s, pw)
        password = ""; showSignIn = false
        biometryAvailable = KeyStore.biometryAvailable
        ensureKeyEntryLater(s)
        if linked { stage = .faceIdOffer } else { await finishOffer() }   // a linked account had Face ID only: offer it beside the password
        return true
    }

    /// After a password sign-in on an iPhone that does not hold the key: core opens the account's key copy with the password and
    /// proves the key. False: no copy that opens, or it could not be asked or kept; the 12 words are asked then.
    private func openWithPasswordCopy() async -> Bool {
        let s = session, st = store, pw = password, device = store.deviceId
        let opened: (Data, Data, Bool)? = await Task.detached(priority: .userInitiated) { () -> (Data, Data, Bool)? in
            guard (try? s.openPasswordCopy(password: pw)) == true, let sealed = try? s.sealMasterKey(password: pw),
                  let sealedSession = try? s.sealSession(deviceId: device) else { return nil }
            return (sealed, sealedSession, Self.opensKeptRows(s))
        }.value
        guard session === s, password == pw else { return true }   // signed out or started over meanwhile: nothing to ask here
        guard let (sealed, sealedSession, same) = opened else { return false }
        // `same`, not "proved": the key is this account's, but what is kept on this iPhone may be another account's.
        st.save(sealed: sealed, session: sealedSession, email: email, keyProved: same)
        password = ""; showSignIn = false
        biometryAvailable = KeyStore.biometryAvailable
        ensureKeyEntryLater(s)
        stage = .faceIdOffer
        return true
    }

    /// Puts the account's key copy on the server when it has none, in the background. Best effort: nothing is shown, and the
    /// next unlock with the password tries again.
    func ensurePasswordCopyLater(_ s: PassSession, password: String) {
        guard !password.isEmpty else { return }
        Task.detached(priority: .utility) { try? s.ensurePasswordCopy(password: password) }
    }

    nonisolated private static let keyLog = Logger(subsystem: "io.beebeeb.pass", category: "keyentry")

    /// pass-ios-launch 64: writes or completes the Beebeeb Pass entry (62), off the main actor. Silent on success; a failure is one
    /// debug-log line (the error text, never the words) and never blocks anything. A password the person typed is never written
    /// (Guus 12-22), so there is no way to pass one here; nil leaves a password the entry already has as it is. A vault that
    /// had no entry, or an entry the crate wrote again, shows in the list at once. The crate makes or completes no entry in travel
    /// mode, or when that is not known.
    func ensureKeyEntry(_ s: PassSession, words: String? = nil) async {
        if let words { typedWords = words }
        guard mayWrite else { return }   // the words wait for a plan
        let typed = typedWords
        let (changed, travels): (Bool?, Bool) = await Task.detached(priority: .utility) {
            do {
                let had = (try? s.keyEntry()) != nil
                var moved = false
                do { moved = try s.ensureKeyEntry(words: typed, accountPassword: nil).moved > 0 }
                catch PassFfiError.MasterKeyMismatch where typed != nil {
                    Self.keyLog.error("the typed words are not of this key, dropped")
                    _ = try s.ensureKeyEntry(words: nil, accountPassword: nil)
                    moved = true   // the first call may have written an entry before it refused the words
                }
                return (!had || moved, false)
            } catch {
                Self.keyLog.error("key entry not written: \(Self.message(error), privacy: .public)")
                return (nil, Self.raw(error).contains("travel_mode"))
            }
        }.value
        guard let changed else {   // the typed words stay for a later vault load
            let wait: TimeInterval = entryRetry.map { $0.wait == 60 ? 300 : 900 } ?? 60
            if typedWords != nil { entryRetry = (Date().addingTimeInterval(wait), wait, plans.delivered) }
            // The crate writes an entry in its own envelope before it stops on travel mode, and does not say so then.
            if travels, stage == .unlocked, session === s { await loadItems() }
            return
        }
        if typedWords == typed { typedWords = nil }
        if changed, stage == .unlocked, session === s { await loadItems() }
        // The check ended without a failure: what it looked at is kept, with the time, for the next unlocks.
        if let mark = entryMark() {
            UserDefaults.standard.set(["mark": mark, "at": Date().timeIntervalSince1970], forKey: Self.entryCheckKey)
        } else {
            UserDefaults.standard.removeObject(forKey: Self.entryCheckKey)
        }
    }

    /// The same, started and not awaited (after the list is shown).
    func ensureKeyEntryLater(_ s: PassSession, words: String? = nil) {
        Task { await ensureKeyEntry(s, words: words) }
    }

    nonisolated private static let entryCheckKey = "entry-check.v1"

    /// After an unlock: the check is left out only when no words were typed, it looked at the same thing last time and that was under 7 days ago.
    private func ensureKeyEntryAfterUnlock(_ s: PassSession) {
        if typedWords == nil, let mark = entryMark(), let saved = UserDefaults.standard.dictionary(forKey: Self.entryCheckKey),
           saved["mark"] as? String == mark, let at = saved["at"] as? Double {
            let age = Date().timeIntervalSince1970 - at
            if age >= 0, age < 7 * 24 * 3600 { return }
        }
        ensureKeyEntryLater(s)
    }

    /// The one account item in the person's own vaults, sealed into a hex SHA256 with the email, this build and the vault ids: nil when there is nothing to check.
    private func entryMark() -> String? {
        let index = VaultIndex.shared
        guard index.loaded else { return nil }
        let own = index.vaults.filter(\.isOwn), ownIds = Set(own.map(\.id))
        let accounts = index.all.filter { $0.item.type == "account" && ownIds.contains($0.vaultId) }
        guard accounts.count == 1, let account = accounts.first else { return nil }
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? ""
        var parts = [email, version]
        parts += own.map(\.id).sorted()
        parts += [account.vaultId, account.id, String(account.item.updated)]
        return SHA256.hash(data: Data(parts.joined(separator: "\n").utf8)).map { String(format: "%02x", Int($0)) }.joined()
    }

    nonisolated private static func raw(_ e: Error) -> String {
        switch e {
        case PassFfiError.Failed(let m): return m
        case FetchError.Network(let m): return m
        default: return "\(e)"
        }
    }

    /// The server refused a write because the account's plan has no Pass right now.
    nonisolated static func refusedByPlan(_ raw: String) -> Bool {
        ["pass_not_enabled", "pass_read_only", "pass_sync_stopped"].contains { raw.contains($0) } || planRefusalIn(message: raw, known: nil) != nil
    }

    nonisolated static var offlineCopy: String { String(localized: "You're offline. Check your connection and try again.") }
    /// Title of the notice on the sign-in screen when an ended session has no vault list on this iPhone to open.
    nonisolated static var signInForPasswordsCopy: String { String(localized: "Sign in to get your passwords back") }
    /// Title of the notice on the sign-in screen after another device signed this iPhone out.
    nonisolated static var signedOutElsewhereCopy: String { String(localized: "You were signed out") }
    /// Any sync or write on an ended session (`EndedSessionFetch`).
    nonisolated static var sessionEndedCopy: String { String(localized: "You were signed out. Sign in to sync and make changes.") }

    nonisolated static func message(_ e: Error) -> String {
        if case PassFfiError.Conflict = e { return conflictCopy }
        let raw = Self.raw(e)
        if raw.contains(EndedSessionFetch.code) { return sessionEndedCopy }
        if refusedByPlan(raw) { return KeyStore().hasAccount ? AppModel.planExpiredCopy : AppModel.syncNeedsPlanCopy }
        if raw.contains("key_entry_not_yours") { return entryNotYoursCopy }
        if raw.contains("key_entry_open") { return tryAgainCopy }
        if raw.contains("key_entry_protected") {
            return String(localized: "The entry with your 12 words can't be shared, moved or deleted, and neither can the vault it is in.")
        }
        if raw.contains("travel_mode") { return String(localized: "Travel mode is on in your account. Turn it off, then try again.") }
        if raw.contains("other_vault_unread") { return String(localized: "Pass couldn't read all your vaults, so it can't tell what you already have. Try again, or turn off \"Update matching items\" first.") }
        if raw.contains("unknown vault") { return SharedGate.vaultGone }
        if raw.contains("item_has_attachments") { return moveHasFilesCopy }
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
        if raw.contains("rate_limited") { return String(localized: "Too many tries. Wait a moment and try again.") }
        if raw.contains("invalid master key") { return String(localized: "That didn't open your vault. Check what you typed and try again.") }
        if raw == "locked" || raw.hasSuffix(": locked") { return String(localized: "Pass is locked. Unlock it and try again.") }
        return calm(raw)
    }

    /// The lock screen of a synced vault: this iPhone opens with the password it was signed in with. A password changed
    /// on another device is asked of the server beside it (`unlockWithServer`); this is the one that is only wrong.
    nonisolated static var wrongUnlockPasswordCopy: String {
        String(localized: "That password isn't right. Try again.")
    }

    /// The typed password did not open the key here and the server could not be asked whether it is the new one.
    nonisolated static var unlockUncheckedCopy: String {
        String(localized: "That password doesn't open Pass on this \(BBDevice.word), and Beebeeb can't be reached to check it.")
    }

    /// A real clash of the same field on two devices (the merging save could not combine the edits).
    nonisolated static var conflictCopy: String { String(localized: "This item was changed on another device too. Your edit is kept; check it and save again.") }

    /// Something of the vault could not be read, checked or written this time.
    nonisolated static var tryAgainCopy: String { String(localized: "Pass couldn't finish this. Check your connection, then try again.") }

    /// The Beebeeb Pass entry in a vault that somebody else owns.
    nonisolated static var entryNotYoursCopy: String { String(localized: "Only the owner of this vault can change this entry.") }

    /// Core refuses to move an item that holds files (`item_has_attachments`).
    nonisolated static var moveHasFilesCopy: String { String(localized: "This item has attachments. Remove them first, then move the item.", comment: "Move to vault: why an item with files cannot move") }

    /// Pass sync is a paid plan or trial only: no price, no purchase link, no web link.
    nonisolated static var syncNeedsPlanCopy: String { String(localized: "Sync comes with a Beebeeb plan. Your vault stays offline on this \(BBDevice.word).") }

    /// Signed-in account whose plan ended: no "stays offline" (the vault is still synced, only writes are refused).
    nonisolated static var planExpiredCopy: String { String(localized: "Your Beebeeb plan has ended. Choose a plan to keep syncing.") }

    /// The refusal copy on a signed-in synced account (not the offline vault, not the Turn-on-sync flow) means: show the paywall.
    nonisolated static func refusesPlan(_ error: String?, stage: Stage, local: Bool) -> Bool {
        (error == syncNeedsPlanCopy || error == planExpiredCopy) && stage == .unlocked && !local
    }

    /// Raw core or server text ("http 409: {...}", "bad format ...") never reaches the person.
    nonisolated static func calm(_ raw: String) -> String {
        let r = raw.lowercased()
        if r.contains("needs a newer version of the app") { return String(localized: "This item needs a newer version of Pass. Nothing was changed.") }
        let technical = ["http ", "{", "}", "bad format", "peer_key", "invite_not", "status ", "error domain", "0x", "::", "exception", "auth: "]
        if raw.isEmpty || technical.contains(where: { r.contains($0) }) { return String(localized: "Something went wrong. Nothing was changed. Try again in a moment.") }
        return raw
    }

    // MARK: sign-in

    func signIn(email: String, password: String) async {
        let s = session
        guard let r = await run({ try s.signIn(email: email, password: password) }), session === s else { return }
        self.email = email; self.password = password
        if r == .secondFactor { stage = .secondFactor; return }
        await enterRecovery()
    }

    func verifySecondFactor(_ code: String) async {
        let s = session
        guard await run({ try s.verifySecondFactor(code: code) }) != nil, session === s else { return }
        if wantsLink { wantsLink = false; stage = .signedOut; await beginLink(); return }
        await enterRecovery()
    }

    /// Signed in, keys not here yet. An account with no plan sees the paywall first (journey map B: Choose a plan -> paywall,
    /// keys only after a plan or offline is chosen); the plan call needs the session only, not the keys.
    /// When this iPhone still holds the account's sealed key (its session had ended), the vault opens at once; so it does when
    /// the password opens the account's key copy.
    func enterRecovery() async {
        if await reopenWithKeptKey() { return }
        let s = session
        let j = try? await Task.detached { try s.applePlanState() }.value
        guard session === s else { return }   // signed out meanwhile
        planGate = Self.noPlan(j)
        if !planGate, !password.isEmpty, await openWithPasswordCopy() { return }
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
        // Turned on in Settings: now there is a card. After a sign-in the first list of vaults leaves it.
        if faceIdEnabled, session === s, stage == .unlocked, !localUnlocked, !readOnly { SharedCardKeeper.keep(session: s) }
        // Only the first-run offer moves on to the AutoFill offer; turned on from Settings the person stays there.
        if ok != nil, stage == .faceIdOffer { endFaceIdOffer() }
    }

    /// Account Face ID offer done (on, skipped or unavailable): the AutoFill offer is next.
    func endFaceIdOffer() { error = nil; stage = .autofillOffer }

    func finishOffer() async {
        error = nil
        stage = .unlocked
        loadPeers()
        let copy = copyPassword; copyPassword = nil
        await loadVaults()
        if let copy, session === copy.session, stage == .unlocked { ensurePasswordCopyLater(copy.session, password: copy.password) }
    }

    func disableFaceID() {
        store.disableFaceID(); faceIdEnabled = false
        if !store.opensWithDevice { SharedCardKeeper.withdraw() }
    }

    /// PI-02 / 02b: Face ID unlock. A miss leaves the screen locked with the password fallback.
    func unlockWithFaceID() async {
        guard faceIdEnabled, !busy, let sealedBio = store.sealedBio, let sealedSession = store.sealedSession else { return }
        let secret: SecretBox
        do { secret = SecretBox(try await store.faceIdSecret(reason: "Unlock Pass")) }
        catch KeyStore.BioError.gone { disableFaceID(); error = "\(Biometry.word) changed on this \(BBDevice.word). Use your password."; return }
        catch { faceIdFailed = true; return }
        defer { secret.wipe() }
        faceIdFailed = false
        let matchedAt = Date()
        Signpost.begin("unlock-to-list")
        let s = session, device = store.deviceId, st = store
        let open: @Sendable (PassSession) throws -> Void = { try st.unlockWithSecret($0, slot: .bio, sealed: sealedBio, secret: secret.data, sealedSession: sealedSession, deviceId: device) }
        guard let ahead = await unlockSession({ try open(s) }) else {
            if session === s { await openAfterRefusal(open) }
            return
        }
        guard session === s else { return }   // signed out while it opened
        stage = .unlocked
        #if DEBUG
        Self.timing.notice("faceid_to_unlocked_ms=\(Int(Date().timeIntervalSince(matchedAt) * 1000))")
        #endif
        await loadVaults(ahead: ahead)
        ensureKeyEntryAfterUnlock(s)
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
    /// Off the main actor: the seal waits for whatever request holds the session.
    func savePeersIfDirty() async {
        let s = session
        let sealed = await Task.detached(priority: .userInitiated) { () -> String? in
            var out: String?
            PeerPersist.save(dirty: s.peersDirty, blob: s.peersBlob, write: { out = $0 }, saved: s.peersSaved)
            return out
        }.value
        guard let sealed, session === s else { return }   // signed out meanwhile: nothing of that account is written any more
        store.savePeers(Data(sealed.utf8))
    }

    // MARK: lock

    /// Go offline: the copy has begun. The core holds the session until it ends, so a lock in the middle would leave the
    /// app on the lock screen of an account the copy then takes off this iPhone. It waits for `offlineCopyEnded`.
    /// Also the last step of Turn on sync, which takes the offline vault off this iPhone and seals the account's key.
    func offlineCopyBegan() { copyingOffline = true }

    /// The copy failed, or the app is on the offline vault: a lock that came meanwhile happens now.
    func offlineCopyEnded() {
        copyingOffline = false
        if lockAfterCopy { lockAfterCopy = false; lock() }
    }

    func lock() {
        if copyingOffline { lockAfterCopy = true; return }
        if UIApplication.shared.applicationState == .background { lockedInBackground = true }
        if let f = finishingUnlock, f === session { finishingUnlock = nil; dropRunningSignIn() }
        upgradeResume = false   // the cover is not on the tabs: it would stay above the lock screen. The next unlock offers it again.
        TrashSweep.shared.stop()
        PasskeyIdentities.invalidate()   // pa-112: a sync in flight must not write after this lock; the identities stay (Guus 2026-11-27)
        // The UI locks at once; the core lock may queue behind a network pull that holds the session mutex, so it runs off main.
        let locking = session, before = pendingLock, net = fetch, local = localUnlocked, token = fetch.currentToken
        pendingLock = Task.detached(priority: .userInitiated) {
            await before?.value
            if !local { net.closeReads(token); await net.stopReads() }   // an account's list reads end at once; a save or a merge goes on
            locking.lock()
            if !local { net.closeReads(nil) }
        }
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []; typedWords = nil; copyPassword = nil
        unlockSignIn = nil; unlockChecking = false
        twinChecked = false
        VaultIndex.shared.clear(); HealthStore.shared.clear(); RecentUse.shared.clear()   // no decrypted item outlives a lock
        LastFill.clear()
        shownRevision = nil
        freshening = nil; indexing = nil; identityMark = nil
        lockCount += 1; busy = false   // a load that still waits for the server does not keep the lock screen busy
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
            guard session === s else { return }   // signed out while it opened
            let a = session.attemptState()
            if a.waitUntilMs > 0 { unlockWait = Date(timeIntervalSince1970: Double(a.waitUntilMs) / 1000) }
            if lastFailure.contains("rate_limited") {
                let until = lastFailure.split(separator: ":").last.map(String.init) ?? ""
                if let ms = Int64(until), ms > 0 { unlockWait = Date(timeIntervalSince1970: Double(ms) / 1000) }
                error = Self.message(PassFfiError.Failed(message: lastFailure))
                return
            }
            if lastFailure.contains("wrong_password") || lastFailure.contains("local_check_off") {
                // The sealed key opens with the password it was signed in with. A password changed on another device
                // is the new one: the server says which (`unlockWithServer`); without a line the old one still opens.
                await unlockWithServer(password)
                return
            }
            await openAfterRefusal(open)
            return
        }
        guard session === s else { return }
        unlockWait = nil
        faceIdFailed = false
        stage = .unlocked
        await loadVaults(ahead: ahead)
        ensureKeyEntryAfterUnlock(s)
        if stage == .unlocked, session === s, !readOnly { ensurePasswordCopyLater(s, password: password) }
    }

    /// The typed password did not open the sealed key (changed on another device?): a fresh, signed-out session signs
    /// in with it. An accepted password opens the account's key copy, which is sealed again under it
    /// (`finishUnlockSignIn`). A two-step account first asks for the code here (stage `.secondFactor`, `unlockSignIn`),
    /// and its code that did finish ends in the same place. Refused: the password is wrong. Not checked (no line,
    /// server error): the error says so and nothing on this iPhone changes. The kept sealed session is not ended at the
    /// server: the new one is written over it (`KeyStore.save`).
    private func unlockWithServer(_ pw: String) async {
        guard let kept = store.email, !kept.isEmpty, !unlockChecking else { error = Self.wrongUnlockPasswordCopy; return }
        let old = session, n = lockCount
        let f: any HttpFetch = unlockFetch ?? fetch
        let fresh = PassSession.signedOut(fetch: f)
        unlockChecking = true; busy = true; error = nil; unlockSignIn = pw
        unlockTry += 1
        let turn = unlockTry
        /// Ends a fresh session that is not used, at the server too, with its own token. Never the fetch's token: that is the kept session's.
        func release() {
            let bg = BackgroundWork.begin("pass-unlock-check")
            Task.detached(priority: .userInitiated) {
                fresh.signOutRemote()
                await MainActor.run { BackgroundWork.end(bg) }
            }
        }
        let work = Task.detached(priority: .userInitiated) { () -> Result<SignInResult, Error> in Result { try fresh.signIn(email: kept, password: pw) } }
        // A line that answers nothing: after 10 s the page is free again; the guards below drop what still comes.
        let limit = Task { [weak self] in
            try? await Task.sleep(for: .seconds(10))
            guard let self, !Task.isCancelled, self.session === old, self.stage == .locked, self.lockCount == n, self.unlockTry == turn, self.unlockSignIn == pw else { return }
            self.unlockSignIn = nil; self.unlockChecking = false; self.busy = false
            self.error = Self.unlockUncheckedCopy
        }
        let r = await work.value
        limit.cancel()
        if unlockTry == turn { unlockChecking = false }   // another try may run by now
        switch r {
        case .failure(let e):
            guard session === old, stage == .locked, n == lockCount, unlockTry == turn, unlockSignIn == pw else { return }
            unlockSignIn = nil; busy = false
            error = Self.unlockServerFailure(e)
        case .success(.secondFactor):
            guard session === old, stage == .locked, n == lockCount, unlockTry == turn, unlockSignIn == pw else { release(); return }
            email = kept; password = pw; session = fresh; PushSync.shared.sessionReplaced()   // busy = false via `session`; the code step finishes on this session
            stage = .secondFactor
        case .success(.signedIn):
            guard session === old, stage == .locked, n == lockCount, unlockTry == turn, unlockSignIn == pw else { release(); return }
            email = kept; password = pw; session = fresh; PushSync.shared.sessionReplaced()
            await finishUnlockSignIn(pw: pw, kept: kept)
        }
    }

    /// The check on the lock screen failed before any sign-in: what the lock screen says. A refusal is a wrong
    /// password; a rate limit its own words; a deleted account says so; anything not checked (no line, server error)
    /// says that nothing was checked.
    nonisolated static func unlockServerFailure(_ e: Error) -> String {
        let raw = Self.raw(e)
        if raw.contains("invalid_credentials") || raw.contains("wrong_password") { return wrongUnlockPasswordCopy }
        if raw.contains("rate_limited") { return message(e) }
        if raw.contains("account_deleted") {
            return String(localized: "This account was deleted. To use Beebeeb again, create an account with another email address.", comment: "Lock screen: the server says the account no longer exists")
        }
        if raw.contains("password_locked") || raw.contains("account_locked") { return message(e) }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") { return unlockUncheckedCopy }
        if raw.contains("server (") || raw.contains("http 5") { return unlockUncheckedCopy }
        return message(e)
    }

    /// Signed in again on the lock screen with a password the server accepted: the account's key copy opens
    /// the vault under the new password and is sealed again here, as after a sign-in. No copy that opens: the key under
    /// Face ID, else the 12 words (`stage = .recovery`, the password kept to seal them via `finishWithPhrase`). The session
    /// is a fresh one and the old sealed copy is replaced, so the old sealed session is not resumed.
    func finishUnlockSignIn(pw: String, kept: String) async {
        let s = session, st = store, device = st.deviceId, n = lockCount
        // No question about the plan here: the account is on this iPhone already, and an ended plan opens to read, as at every unlock.
        busy = true; error = nil; planGate = false
        var opened: (Data, Data, Bool)?
        if !pw.isEmpty {
            finishingUnlock = s
            let r: Result<(Data, Data, Bool)?, Error> = await Task.detached(priority: .userInitiated) {
                Result {
                    guard try s.openPasswordCopy(password: pw) else { return nil }
                    return (try s.sealMasterKey(password: pw), try s.sealSession(deviceId: device), Self.opensKeptRows(s))
                }
            }.value
            if finishingUnlock === s { finishingUnlock = nil }
            guard session === s, n == lockCount, stage != .unlocked else { return }   // `lock` ended this session
            switch r {
            case .success(let o): opened = o
            case .failure(let e):
                // No answer says nothing about the copy: back to the lock page, not to the 12 words.
                if Self.unlockServerFailure(e) == Self.unlockUncheckedCopy {
                    leaveSignIn(); error = Self.unlockUncheckedCopy
                    return
                }
            }
        }
        guard let (sealed, sealedSession, same) = opened else {
            if await reopenWithKeptKey() {   // as enterRecovery: the key this iPhone holds under Face ID goes before the 12 words
                if session === s, n == lockCount { planGate = false; unlockSignIn = nil; unlockChecking = false; unlockWait = nil }
                return
            }
            guard session === s, n == lockCount else { return }
            busy = false; unlockWait = nil; error = nil
            stage = .recovery
            return
        }
        // `same`, not "proved": as `openWithPasswordCopy`.
        st.save(sealed: sealed, session: sealedSession, email: kept, keyProved: same)
        unlockSignIn = nil; unlockChecking = false; unlockWait = nil
        password = ""; error = nil; showSignIn = false
        biometryAvailable = KeyStore.biometryAvailable
        copyPassword = (s, pw)
        ensureKeyEntryLater(s)
        busy = false
        if st.faceIdEnabled { await finishOffer() } else { stage = .faceIdOffer }
    }

    // MARK: vault

    /// One background refresh for everybody who only asks if there is news (live sync poll and connect, Home on return,
    /// the Vault list after the background, the foreground in App.swift). A freshen of this session that began less than
    /// 2 seconds ago or still runs is waited for; else the vault list is loaded quietly (`quiet`) and the index refresh
    /// `loadItems` started is waited for.
    func freshen() async {
        if let f = freshening, f.session === session, f.running || f.started > Date().addingTimeInterval(-2) {
            await f.task.value
            return
        }
        let s = session, started = Date()
        let task = Task { [weak self] in
            guard let self, self.session === s else { return }
            self.listLive = false
            await self.loadVaults(quiet: true)
            if let t = self.indexing { await t.value }
            self.freshened(started)
        }
        freshening = (s, started, task, true)
        await task.value
    }

    /// The load that began at `started` ended. Without the server's own answer it was no refresh: the next ask goes out.
    private func freshened(_ started: Date) {
        guard freshening?.started == started else { return }
        if listLive { freshening?.running = false } else { freshening = nil }
    }

    /// An event of another device waits for a freshen of this session that still runs, then does its own quiet load,
    /// so a change that came while that freshen ran is never left out.
    func waitForFreshen() async {
        if let f = freshening, f.session === session { await f.task.value }
    }

    private func indexRefresh() -> Task<Void, Never> {
        let s = session
        return Task { [weak self] in
            guard let self, self.session === s else { return }
            await VaultIndex.shared.refresh(app: self)
        }
    }

    /// `afterLocalCreate`: the offline create loads its new vault while the stage is still a setup step (canLoadVaults stays unlocked-only).
    /// `ahead`: what the unlock is already reading (`unlockSession`); without it, or when it failed, the list is read here.
    /// `quiet`: a background load: nothing is busy, and no vault is read again only for the QuickType identities.
    func loadVaults(afterLocalCreate: Bool = false, ahead: Task<Preload?, Never>? = nil, quiet: Bool = false) async {
        guard ahead != nil else {
            await Perf.time("loadVaults") { await loadVaultsInner(afterLocalCreate: afterLocalCreate, ahead: nil, quiet: quiet) }
            return
        }
        // The load of an unlock counts as a freshen: the socket that opens right after it shares it and asks nothing twice.
        let s = session, started = Date()
        listLive = false
        let load = Task { await Perf.time("loadVaults") { await self.loadVaultsInner(afterLocalCreate: afterLocalCreate, ahead: ahead, quiet: quiet) } }
        let all = Task { [weak self] in
            await load.value
            if let t = self?.indexing { await t.value }
            self?.freshened(started)
        }
        freshening = (s, started, all, true)
        await load.value
    }

    private func loadVaultsInner(afterLocalCreate: Bool, ahead: Task<Preload?, Never>?, quiet: Bool) async {
        let s = session, tick = shareTick   // before anything of this load: a share refresh that ends after this point counts
        // A foreground reload can land on a session that just auto-locked: do nothing, so Face ID's prompt is not blocked.
        guard afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        var pre: Preload?
        if let ahead {
            let n = lockCount
            busy = true; pre = await ahead.value
            if session === s, n == lockCount { busy = false }
        }
        guard session === s, afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }   // locked meanwhile: nothing goes on screen or in memory
        if pre?.kept == true, let kept = pre {
            vaults = kept.vaults
            if selected == nil && leftMarker == nil { selected = Decode.firstVault(kept.vaults) }
            if let sel = selected, let sh = kept.shown, sh.vault == sel.id {
                items = sh.items; shownRevision = (sh.vault, sh.revision)
            }
            await VaultIndex.shared.seed(app: self, vaults: kept.vaults, first: kept.shown)
            guard session === s, afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
            pre = nil   // the news goes on as a normal load
        }
        let list: [VaultInfo], live: Bool
        if let pre { list = pre.vaults; live = pre.live; if live { sessionWorks() } }
        else if localUnlocked || afterLocalCreate {
            guard let json = await run({ try s.listVaults() }, quiet: quiet), let l = try? Decode.vaults(json) else { return }
            list = l; live = true
        } else {
            guard let r = await runLoad({ try Self.accountVaults(s) }, quiet: quiet) else {
                if syncStopped {
                    if vaults.isEmpty { access.noCopy = true; await VaultIndex.shared.refresh(app: self) }
                    return
                }
                if session === s { await loadFailedWhileOpen() }   // not of an account that was signed out meanwhile
                return
            }
            list = r.list; live = r.live; if live { sessionWorks() }
        }
        guard session === s, afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }   // the list of an account that was signed out meanwhile is not shown in the next one
        if live { listLive = true }
        if live, !localUnlocked, !afterLocalCreate, session === s { UnsavedLogins.learnTravel(list, fetch: fetch, token: fetch.currentToken) }
        if !localUnlocked, !afterLocalCreate, !(pre != nil && !live) { access.noCopy = syncStopped && !PassAccessStore.readsOpen && list.isEmpty }
        var list2 = list, first = false
        if list2.isEmpty && !localUnlocked && !readOnly && live && mayWrite && !access.noCopy {
            if let made = await firstVault(s, quiet: quiet) { list2 = made; first = !made.isEmpty }
            guard session === s, afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        }
        vaults = list2
        VaultIndex.shared.keepOnly(Set(list2.map(\.id)))   // vaults that are hidden or left go from every list, without waiting for the server
        if let sel = selected, !list2.contains(where: { $0.id == sel.id }) {
            selected = nil; items = []
            // Travel mode hides a shared vault too, and that one was not left. Not known: nothing is said.
            if let gone = Self.leftMarker(vanished: sel, shared: sharedVaultIds) {
                let travelling = await Task.detached { try? Self.travelling(s) }.value
                guard session === s, afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
                if travelling == false, selected == nil { leftMarker = gone }
            }
        }
        if selected == nil && leftMarker == nil { selected = Decode.firstVault(list2) }
        await loadItems(listed: list2, preloaded: pre?.shown, sharesSince: tick, quiet: quiet)
        if first, session === s, stage == .unlocked { saveWaitingAfterNewVault() }   // the flush before the list had no vault for them
        if live, session === s, stage == .unlocked { TrashSweep.shared.opened(self) }
        if access.noCopy, session === s, stage == .unlocked { await VaultIndex.shared.refresh(app: self) }
        // Now there is a vault for the entry Beebeeb Pass: at the sign-in there was none, or the words came from a recovery.
        if first { entryRetry = nil }
        let due = typedWords != nil && !list2.isEmpty && (entryRetry.map { $0.at <= Date() || $0.bought != plans.delivered } ?? true)
        if first || due { ensureKeyEntryLater(s) }
    }

    /// An empty second "Personal" vault left by a first vault made twice goes by itself, once per unlock, in the
    /// background, only when two such vaults are listed and there is a network. Core decides and keeps both on any
    /// doubt; when one went, the list is read again.
    // Off until the server refuses to delete a vault that is not empty.
    private func dropTwinIfListed(_ list: [VaultInfo], _ s: PassSession) {
        guard !twinChecked, !localUnlocked, !readOnly, session === s else { return }
        let owned = list.filter { $0.role == "owner" }
        guard owned.count == 2, owned.allSatisfy({ $0.name == "Personal" }) else { return }
        Task { [weak self] in
            guard await ICloudPlace.online(), let self, self.session === s, !self.twinChecked else { return }
            self.twinChecked = true
            let gone = await Task.detached(priority: .utility) { try? s.dropEmptyTwin() }.value
            guard gone != nil, self.session === s, self.stage == .unlocked else { return }
            await self.loadVaults()
        }
    }

    /// A new account owns no vault: creates "Personal" (as desktop does) and returns the list with it. Never over an empty
    /// list caused by travel mode, and never when the travel state is unknown. The load of the sign-in and the refresh at
    /// the opening of the live socket can both find the list empty: the second waits for the first, and a load that comes
    /// after it reads the list again before it creates anything.
    private func firstVault(_ s: PassSession, quiet: Bool = false) async -> [VaultInfo]? {
        while let making = makingFirstVault, making.session === s {
            if let made = await making.task.value { return made }
            if makingFirstVault?.task == making.task { makingFirstVault = nil }
            guard session === s, Self.canLoadVaults(stage: stage) else { return nil }   // that one failed: this load tries once itself
        }
        let task = Task { () -> [VaultInfo]? in
            let travelling = await Task.detached { try? Self.travelling(s) }.value
            if let travelling, session === s, stage == .unlocked, !localUnlocked { UnsavedLogins.noteTravel(travelling) }
            guard travelling == false, let now = await run({ try s.listVaults() }, quiet: quiet), let list = try? Decode.vaults(now) else { return nil }
            guard list.isEmpty else { return list }
            guard await run({ try s.createVault(name: "Personal", icon: "") }, quiet: quiet) != nil,
                  let after = await run({ try s.listVaults() }, quiet: quiet) else { return nil }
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
        // At the end: the card is only kept once the ended mark is gone.
        defer { if !localUnlocked, !readOnly { SharedCardKeeper.keep(session: session) } }
        guard sessionEnded else { return }
        store.clearSessionEnded(); sessionEnded = false
    }

    /// "You left this vault" only for a vault that was shared with this account; any other vanished vault gives no marker, nor does one
    /// that travel mode hides (`loadVaults` asks).
    nonisolated static func leftMarker(vanished: VaultInfo, shared: Set<String>) -> VaultInfo? {
        shared.contains(vanished.id) ? vanished : nil
    }

    /// A reload only runs on an unlocked session; on a locked one it would set busy and a raw "locked" error.
    nonisolated static func canLoadVaults(stage: Stage) -> Bool { stage == .unlocked }

    func loadItems(quiet: Bool = false) async { await Perf.time("loadItems") { await loadItems(listed: nil, preloaded: nil, quiet: quiet) } }

    /// A write this iPhone just made (a save, or nil for a trash) at the vault's new revision: the index takes the row
    /// at once, and the open list shows it in its place before any pull.
    func wrote(vault: String, id: String, row: VaultItem?, revision: UInt64) {
        VaultIndex.shared.take(vault: vault, id: id, item: row, revision: revision)
        if selected?.id == vault { items = VaultIndex.placed(row, id: id, in: items) }
    }

    /// A pulled list with the rows this iPhone wrote that this pull has not reached yet.
    func withOwn(_ vault: String, _ revision: UInt64, _ items: [VaultItem]) -> [VaultItem] {
        VaultIndex.shared.withOwn(vault, revision, items)
    }

    /// Shows the selected vault's list. With nothing of that vault on screen, the list comes first from the index, the
    /// sealed cache (`ItemCache`) or `preloaded`; then only the rows since its revision are pulled. Opening, decoding and
    /// sorting run off the main actor. `listed`: the vault list `loadVaults` just read, so the identity write does not
    /// list again. `preloaded`: the cached list the unlock already opened. `quiet`: a background load: nothing is busy.
    private func loadItems(listed: [VaultInfo]?, preloaded: (vault: String, revision: UInt64, items: [VaultItem])?, sharesSince: Int? = nil, quiet: Bool = false) async {
        // No vault selected (left or revoked): its logins leave QuickType at once.
        guard let v = selected else {
            items = []; shownRevision = nil
            indexing = indexRefresh()   // vaults that are hidden or left leave the index at once
            writeIdentities(loaded: [:], listed: listed, sharesSince: sharesSince, quiet: quiet)
            return
        }
        let s = session, vid = v.id, cached = !localUnlocked   // the offline vault's store is already on this iPhone
        var shown: (revision: UInt64, items: [VaultItem])?
        if let r = shownRevision, r.vault == vid, items.first?.vaultId == vid { shown = (r.revision, items) }
        else if cached, let p = preloaded, p.vault == vid {
            shown = (p.revision, p.items)
            items = p.items; shownRevision = (vid, p.revision)
        } else if let h = VaultIndex.shared.heldList(vid) {
            // The list of another vault comes from the index when it holds it, else from the file: no decryption for one.
            shown = (h.revision, h.items)
            items = h.items; shownRevision = (vid, h.revision)
        } else if cached {
            shown = await Task.detached(priority: .userInitiated) { ItemCache.load(session: s, vaultId: vid) }.value
            guard selected?.id == vid, session === s else { return }
            if let shown { items = shown.items; shownRevision = (vid, shown.revision) }
        }
        let base = shown
        let pulled: ItemCache.Pulled? = await runLoad({
            cached ? try ItemCache.pull(session: s, vaultId: vid, shown: base) : try ItemCache.full(session: s, vaultId: vid, cache: false)
        }, quiet: quiet)
        guard let p = pulled else {
            guard session === s else { return }
            await loadFailedWhileOpen()
            // The vault is gone here (left, taken back, hidden by travel mode): the list of vaults is read again and says so.
            if listed == nil, cached, session === s, stage == .unlocked, selected?.id == vid,
               lastFailure.contains("unknown vault") || lastFailure.contains("http 404") { await loadVaults() }
            return
        }
        guard selected?.id == vid, session === s else { return }
        if let r = shownRevision, r.vault == vid, p.revision < r.revision {
            VaultIndex.shared.note(vid, revision: p.revision, items: p.items, reached: p.reached)   // an answer older than what is shown is dropped
            return
        }
        let list = withOwn(vid, p.reached, p.items)
        if p.changed { items = list }
        shownRevision = cached ? (vid, p.revision) : nil
        Task.detached(priority: .utility) { p.persist() }
        VaultIndex.shared.note(vid, revision: p.revision, items: list, reached: p.reached)   // the index pass uses this list, no second request
        indexing = indexRefresh()   // every vault for Home, Vaults, Search; after the list, never before it
        writeIdentities(loaded: [vid: p.items], listed: listed, sharesSince: sharesSince, quiet: quiet)   // po-i16: after unlock and every save/delete
    }

    /// PrivacyCover.releaseAfterLock took it over; the next return to the app decides again.
    func clearLockOnReturn() { lockOnReturn = false; lockedInBackground = false }

    /// The QuickType identities, after the index refresh that `loadItems` started: they come from the index's lists, so
    /// nothing is pulled again for them. A quiet load writes them only when a vault changed. After a vault load (`sharesSince`,
    /// the share marker when that load began) it waits for the ShareModel.refresh the list view starts, so that refresh
    /// never queues behind this on the session.
    private func writeIdentities(loaded: [String: [VaultItem]], listed: [VaultInfo]?, sharesSince: Int? = nil, quiet: Bool = false) {
        Task { [weak self] in
            guard let self else { return }
            if let t = self.indexing { await t.value }
            await self.identityWrite(loaded: loaded, listed: listed, sharesSince: sharesSince, quiet: quiet)
        }
    }

    /// Writes the QuickType identities from `VaultIndex.shared.all` after its refresh, only when every listed vault is
    /// held by the index (never a part of the vaults) and the sorted "vault:revision" mark differs from the one last
    /// written. `force`: a return to the foreground writes always, because iOS may have changed its list while Pass was away.
    /// `quiet`: a background load writes only from what the index holds. No vault at all empties the list once.
    private func identityWrite(loaded: [String: [VaultItem]], listed: [VaultInfo]?, sharesSince: Int? = nil, force: Bool = false, quiet: Bool = false) async {
        guard stage == .unlocked else { return }
        let s = session, cached = !localUnlocked, n = lockCount
        if let t = indexing { await t.value }
        guard stage == .unlocked, session === s else { return }
        let idx = VaultIndex.shared
        var ids = vaults.map(\.id), revs = idx.revisions
        if !quiet, !ids.isEmpty, ids.contains(where: { revs[$0] == nil }) {
            await idx.refresh(app: self)   // not held yet: one pass, then decide
            guard stage == .unlocked, session === s else { return }
            ids = vaults.map(\.id); revs = idx.revisions
        }
        let ready = !ids.isEmpty && ids.allSatisfy { revs[$0] != nil }
        if quiet, !ready, !ids.isEmpty { return }   // a background load never reads all vaults for this
        let mark = ids.sorted().compactMap { id in revs[id].map { "\(id):\($0)" } }.joined(separator: ",")
        if ready || ids.isEmpty, !force, mark == identityMark { return }   // the same vaults at the same revisions: nothing to write
        // Every listed vault held: the index's list as it is when it is written, no pull. Never a part of the vaults: read them all.
        await PasskeyIdentities.write(session: s) { [weak self] in
            if let tick = sharesSince { await self?.sharesRefreshed(since: tick) }
            if ready {
                return try await MainActor.run {
                    // A lock emptied the index: its list says nothing about the vaults.
                    guard let self, self.session === s, self.lockCount == n, self.stage == .unlocked else { throw CancellationError() }
                    return VaultIndex.shared.all
                }
            }
            return try await Task.detached(priority: .utility) {
                var all: [VaultItem] = []
                for v in try listed ?? Decode.vaults(try s.listVaults()) {
                    if let have = loaded[v.id] { all += have; continue }
                    let p = cached ? try ItemCache.pull(session: s, vaultId: v.id, shown: nil) : try ItemCache.full(session: s, vaultId: v.id, cache: false)
                    p.persist()
                    all += p.items
                }
                return all
            }.value
        }
        if ready || ids.isEmpty, stage == .unlocked, session === s, n == lockCount { identityMark = mark }
    }

    /// Returns once ShareModel.refresh wrote `sharedVaultIds` after `tick`, or after 3 seconds.
    private func sharesRefreshed(since tick: Int) async {
        for _ in 0..<60 where shareTick == tick { try? await Task.sleep(nanoseconds: 50_000_000) }
    }

    /// Every return to the foreground (App.swift, after `AutoFillStatus.refresh()`): writes the identities when unlocked and
    /// AutoFill is on. iOS may have changed the store while Pass was away, so it writes even when no vault changed.
    func writeIdentitiesOnForeground() async {
        guard stage == .unlocked, AutoFillStatus.shared.isOn else { return }
        await identityWrite(loaded: [:], listed: nil, force: true)
    }

    /// After a background sync (silent push) moved the cache: rewrites the identities from it. The sealed copy was just
    /// persisted, so this reads no second full pull. Does nothing when locked, AutoFill is off, or the vaults are unchanged.
    func writeIdentitiesAfterSync() async {
        guard stage == .unlocked, AutoFillStatus.shared.isOn else { return }
        await identityWrite(loaded: [:], listed: nil)
    }

    func totp(_ secret: String) -> TotpState? {
        try? totpState(secretOrUri: secret, unixSecs: UInt64(Date().timeIntervalSince1970))
    }

    // MARK: sign-out

    /// `notice`: what the sign-in says from its first moment on.
    func signOut(saying notice: String? = nil) async {
        if localUnlocked { lock(); return }   // an offline vault has no account to sign out of
        linkTask?.cancel(); wantsLink = false; link = nil; typedWords = nil; copyPassword = nil
        live.stop()
        let f = fetch
        if (store.sessionEnded || unlockSignIn != nil), store.hasAccount, [.signedOut, .secondFactor, .recovery].contains(stage) {
            // Backing out of the sign-in after an ended session, or of the server check on the lock screen: only the new,
            // half-done sign-in ends. The kept account stays. A check still at its code step: the fetch's token may be the
            // kept sealed session's, and asking the session would wait for the running request; leaveSignIn ends the new
            // session with its own token.
            let bearer = (store.sessionEnded || stage == .recovery) ? f.takeToken() : nil
            planGate = false; driveCard = nil; continueState = .idle
            leaveSignIn()
            if let bearer { Task.detached { f.revoke(token: bearer) } }
            return
        }
        // Everything leaves this iPhone first; the server hears it last. Taken now: a sign-in while the calls at the end wait must
        // not lose its own session to this logout.
        unlockSignIn = nil   // a password check that still runs ends its own session (`unlockWithServer`)
        let bearer = f.takeToken()
        let bg = BackgroundWork.begin("pass-sign-out")
        TrashSweep.shared.stop()
        await PasskeyIdentities.clear()   // po-i16
        ItemCache.clear(); TrashWatchFile.forget([.account])
        LoginUsage.removeAll()
        LastFill.clear()
        leaveReadOnly()
        // A call to the server can hold the session for up to 30 s: the next sign-in gets a new one, the old one ends behind that call.
        let old = session, pending = pendingLock
        session = PassSession.signedOut(fetch: f); pendingLock = nil
        // Back while the code of a sign-in is still checked: no request had its token yet, so only that session can end it at the server.
        // A second Back in one run finds the token of the first here: at the code step that session always ends itself.
        let late = stage == .secondFactor || (bearer == nil && stage == .recovery)
        Task.detached(priority: .userInitiated) { await pending?.value; if late { old.signOutRemote() } else { old.signOut() } }
        store.wipe()
        VaultRowsCache.clear()
        UserDefaults.standard.removeObject(forKey: Self.entryCheckKey)
        PassAccessStore.follow(false)
        access.forget()
        AttachmentFiles.discardAll()
        sessionEnded = false
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []; password = ""; email = ""
        unlockSignIn = nil; unlockChecking = false
        twinChecked = false
        VaultIndex.shared.clear(); HealthStore.shared.clear(); RecentUse.shared.clear()
        PasskeyIdentities.startClear()   // a write that began while the first clear ran does not stay
        shownRevision = nil
        freshening = nil; indexing = nil; identityMark = nil
        SharedGate.invites = 0
        faceIdEnabled = false; faceIdFailed = false
        showSignIn = true
        planGate = false
        error = notice; unlockWait = nil
        stage = .signedOut
        // Best effort, each up to 30 s on a weak connection: nobody waits for it.
        Task {
            await PushSync.shared.signingOut(fetch: f, bearer: bearer)   // before the revoke: the delete needs the bearer
            if let bearer { await Task.detached { f.revoke(token: bearer) }.value }
            BackgroundWork.end(bg)
        }
        await detectAccount()   // another app of ours may still be signed in: show the "Continue as" card without a relaunch
    }
}
