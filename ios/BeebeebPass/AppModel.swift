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
        didSet { applyStageEffect(Self.stageEffect(from: oldValue, to: stage, local: localUnlocked)) }
    }
    @Published var busy = false
    @Published var error: String? {
        didSet { if Self.refusesPlan(error, stage: stage, local: localUnlocked) { planRefused = true; error = Self.planExpiredCopy } }
    }
    /// A signed-in synced account was refused with pass_not_enabled (its plan ended): the paywall is up.
    @Published var planRefused = false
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
    private var shownRevision: (vault: String, revision: UInt64)?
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
    @Published var signUpStep: SignUpStep = .email
    @Published var recoveryPhrase: [String] = []
    @Published var challenge: [Int] = []
    @Published var minPassword = 12
    @Published var codeLength = 6
    @Published var resent = false
    var localUnlocked = false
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
        m.canDeliver = { [weak self] in guard let self else { return false }; return self.planGate || (self.stage == .unlocked && !self.localUnlocked) }
        return m
    }()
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

    private func applyStageEffect(_ e: StageEffect) {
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
        if store.hasAccount { email = store.email ?? ""; stage = .locked; faceIdEnabled = store.faceIdEnabled }
        else if localExists(storage: GroupStorage.shared) { stage = .localLocked }
        if !store.hasAccount { ItemCache.clear() }   // no account on this iPhone: no item cache either, whichever path removed the account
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
        catch { self.error = Self.message(error); return nil }
    }

    /// What an unlock read ahead, off the main actor: the vault list and the first vault's list from the sealed cache.
    struct Preload: @unchecked Sendable {
        let vaults: [VaultInfo]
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
            guard (try? await unlock.value) != nil, let list = try? Decode.vaults(try s.listVaults()) else { return nil }
            guard let first = list.first, let c = ItemCache.load(session: s, vaultId: first.id) else { return Preload(vaults: list, shown: nil) }
            return Preload(vaults: list, shown: (first.id, c.revision, c.items))
        }
        do { try await unlock.value; return ahead }
        catch { self.error = Self.message(error); return nil }
    }

    nonisolated private static let keyLog = Logger(subsystem: "io.beebeeb.pass", category: "keyentry")

    /// pass-ios-launch 64: writes or completes the Beebeeb Pass entry (62), off the main actor. Silent on success; a failure is one
    /// debug-log line (the error text, never the words) and never blocks anything. `password` is the typed account password, when
    /// there is one. A vault that had no entry shows it in the list at once.
    func ensureKeyEntry(_ s: PassSession, password: String? = nil, words: String? = nil) async {
        let made: Bool = await Task.detached(priority: .utility) {
            do {
                let had = (try? s.keyEntry()) != nil
                _ = try s.ensureKeyEntry(words: words, accountPassword: password)
                return !had
            } catch {
                Self.keyLog.error("key entry not written: \(Self.message(error), privacy: .public)")
                return false
            }
        }.value
        if made, stage == .unlocked, session === s { await loadItems() }
    }

    /// The same, started and not awaited (after the list is shown).
    func ensureKeyEntryLater(_ s: PassSession, password: String? = nil, words: String? = nil) {
        Task { await ensureKeyEntry(s, password: password, words: words) }
    }

    nonisolated static func message(_ e: Error) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        case PassFfiError.Conflict: return conflictCopy
        case FetchError.Network(let m): raw = m
        default: raw = "\(e)"
        }
        if raw.contains("unknown vault") { return SharedGate.vaultGone }
        if raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") {
            return String(localized: "Wrong email or password.")
        }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return String(localized: "You're offline. Check your connection and try again.")
        }
        if raw.contains("invalid recovery phrase") { return String(localized: "These words don't match your master key. Check them against what you saved.") }
        if raw.contains("wrong_words") { return String(localized: "These words don't match your master key. Check them against what you saved.") }
        if raw.contains("code") && (raw.contains("invalid") || raw.contains("expired") || raw.contains("wrong")) {
            return String(localized: "That code is wrong or expired. Check it or ask for a new one.")
        }
        if raw.contains("key_binding_missing") { return String(localized: "Sign in with your password once on this device, then try again.") }
        if raw.contains("pass_not_enabled") { return AppModel.syncNeedsPlanCopy }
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
        error == syncNeedsPlanCopy && stage == .unlocked && !local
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
    func enterRecovery() async {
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
        var secret: Data
        do { secret = try await store.faceIdSecret(reason: "Unlock Pass") }
        catch KeyStore.BioError.gone { disableFaceID(); error = "Face ID changed on this iPhone. Use your password."; return }
        catch { faceIdFailed = true; return }
        defer { KeyStore.wipe(&secret) }
        faceIdFailed = false
        let matchedAt = Date()
        Signpost.begin("unlock-to-list")
        let s = session, device = store.deviceId, st = store
        guard let ahead = await unlockSession({ try st.unlockWithSecret(s, slot: .bio, sealed: sealedBio, secret: secret, sealedSession: sealedSession, deviceId: device) }) else {
            if session.lockState() == "vault_closed" { await signOut() }
            return
        }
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

    func lock() {
        PasskeyIdentities.invalidate()   // pa-112: a sync in flight must not write after this lock; the identities stay (Guus 2026-11-27)
        // The UI locks at once; the core lock may queue behind a network pull that holds the session mutex, so it runs off main.
        let locking = session, before = pendingLock
        pendingLock = Task.detached(priority: .userInitiated) { await before?.value; locking.lock() }
        items = []; vaults = []; selected = nil; leftMarker = nil; sharedVaultIds = []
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
        } else { stage = .locked }
    }

    func unlock(password: String) async {
        guard let sealed = store.sealed, let sealedSession = store.sealedSession else { stage = .signedOut; return }
        let s = session, device = store.deviceId
        Signpost.begin("unlock-to-list")
        guard let ahead = await unlockSession({ try s.unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: device) }) else {
            let a = session.attemptState()
            if a.waitUntilMs > 0 { unlockWait = Date(timeIntervalSince1970: Double(a.waitUntilMs) / 1000) }
            if session.lockState() == "vault_closed" { await signOut() }
            return
        }
        unlockWait = nil
        faceIdFailed = false
        stage = .unlocked
        loadPeers()
        await loadVaults(ahead: ahead)
        ensureKeyEntryLater(s, password: password)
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
        if let pre { list = pre.vaults }
        else {
            guard let json = await run({ try s.listVaults() }), let l = try? Decode.vaults(json) else { return }
            list = l
        }
        guard afterLocalCreate || Self.canLoadVaults(stage: stage) else { return }
        var list2 = list
        if list2.isEmpty && !localUnlocked {
            // A new account owns no vault: create "Personal" (as desktop does). Never over an empty list caused
            // by travel mode, and never when the travel state is unknown.
            // A server without the settings route (404) has no travel mode; any other failure stops here.
            let travelling: Bool? = await Task.detached {
                do { return try s.travelState() } catch { return "\(error)".contains("404") ? false : nil }
            }.value
            if travelling == false,
               await run({ try s.createVault(name: "Personal", icon: "") }) != nil,
               let json2 = await run({ try s.listVaults() }), let l2 = try? Decode.vaults(json2) {
                list2 = l2
            }
        }
        vaults = list2
        if let sel = selected, !list2.contains(where: { $0.id == sel.id }) {
            selected = nil; items = []
            leftMarker = Self.leftMarker(vanished: sel, shared: sharedVaultIds)
        }
        if selected == nil && leftMarker == nil { selected = list2.first }
        await loadItems(listed: list2, preloaded: pre?.shown, sharesSince: tick)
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
        guard let p = pulled, selected?.id == vid, session === s else { return }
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
        linkTask?.cancel(); wantsLink = false; link = nil
        live.stop()
        let f = fetch
        await PushSync.shared.signingOut(fetch: f)   // before the revoke: the delete needs the bearer
        _ = await run({ f.revoke(); return true })
        await pendingLock?.value
        await PasskeyIdentities.clear()   // po-i16
        ItemCache.clear()
        LoginUsage.removeAll()
        LastFill.clear()
        session.signOut()
        store.wipe()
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
