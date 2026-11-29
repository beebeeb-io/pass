import AuthenticationServices
import SwiftUI
import UIKit

/// iOS AutoFill credential provider (PI-09*, PI-S08). Opens the vault with the Face ID secret (or the password) from
/// the shared keychain group, lists the logins for the asking page ranked (best match, recently used here, other
/// logins for the site), hands one back and records that use (the vault's usage file) before the request completes.
/// It also offers one-time codes (PI-S07, S07b), shows the configuration screen iOS asks for when Pass is turned on
/// (PI-S06, S06b), registers passkeys (Passkeys.swift) and takes iOS 26.2's save request: a new login is saved, a changed
/// password is offered as an update first (PI-S09, S09b, 09l). All crypto stays in the crates (uniffi); this only holds screen state.
final class CredentialProviderViewController: ASCredentialProviderViewController {
    private var model: AutoFillModel?
    private var passkeyModel: PasskeyModel?
    /// The record identifier of the QuickType pick being filled ("<vaultId>/<itemId>"), nil for a list request.
    private var wanted: String?

    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        let page = serviceIdentifiers.compactMap { Site.page(of: $0.identifier) }.first ?? SitePage(host: "", path: "")
        presentList(page: page, recordIdentifier: nil)
    }

    /// The AutoFill sheet (locked first, PI-09). With a record identifier it fills that login the moment the vault opens;
    /// when the login is gone it shows the suggestion list.
    private func presentList(page: SitePage, recordIdentifier: String?, codes: Bool = false, save: AFSaveRequest? = nil,
                             saved: (() -> Void)? = nil) {
        let m = AutoFillModel(host: page.host,
                              pick: { [weak self] user, password in
                                  self?.extensionContext.completeRequest(
                                      withSelectedCredential: ASPasswordCredential(user: user, password: password))
                              },
                              cancel: { [weak self] in
                                  self?.extensionContext.cancelRequest(
                                      withError: NSError(domain: ASExtensionErrorDomain,
                                                         code: ASExtensionError.userCanceled.rawValue))
                              })
        m.path = page.path
        m.wantedRecord = recordIdentifier
        if codes {
            m.mode = .codes
            m.pickCode = { [weak self] code in
                self?.extensionContext.completeOneTimeCodeRequest(using: ASOneTimeCodeCredential(code: code))
            }
        }
        if let save {
            m.mode = .save
            m.saveRequest = save
            m.completeSave = saved
        }
        model = m
        embed(Themed { AutoFillSheet().environmentObject(m) })
        // Face ID first when it is set up; the sheet shows the locked frame while it runs (PI-09).
        Task { await m.start() }
    }

    private func embed<V: View>(_ root: V) {
        let hosting = UIHostingController(rootView: root)
        addChild(hosting)
        hosting.view.frame = view.bounds
        hosting.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(hosting.view)
        hosting.didMove(toParent: self)
    }

    // MARK: one-time codes (iOS 18+): the AutoFill sheet in code mode, locked first (PI-S07b), then the codes (PI-S07)

    override func prepareOneTimeCodeCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        let page = serviceIdentifiers.compactMap { Site.page(of: $0.identifier) }.first ?? SitePage(host: "", path: "")
        presentList(page: page, recordIdentifier: nil, codes: true)
    }

    // MARK: save request (iOS 26.2): a new login is saved after unlock, a changed password asks first (PI-S09, S09b, 09l)

    /// The vault is locked every time the extension starts, so a save always needs the sheet.
    @available(iOS 26.2, *)
    override func performWithoutUserInteractionIfPossible(savePasswordRequest: ASSavePasswordRequest) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }

    @available(iOS 26.2, *)
    override func prepareInterface(for savePasswordRequest: ASSavePasswordRequest) {
        // A generated password filled into a form that is not submitted yet: nothing is saved (the submit sends its own request).
        if savePasswordRequest.event == .generatedPasswordFilled {
            extensionContext.completeSavePasswordRequest(completionHandler: nil)
            return
        }
        let page = Site.page(of: savePasswordRequest.serviceIdentifier.identifier) ?? SitePage(host: "", path: "")
        let title = savePasswordRequest.title?.trimmingCharacters(in: .whitespacesAndNewlines)
        let req = AFSaveRequest(user: savePasswordRequest.credential.user, password: savePasswordRequest.credential.password,
                                title: title?.isEmpty == false ? title : nil)
        presentList(page: page, recordIdentifier: nil, save: req) { [weak self] in
            self?.extensionContext.completeSavePasswordRequest(completionHandler: nil)
        }
    }

    // MARK: configuration screen (PI-S06, S06b): iOS shows it once when Pass is turned on under AutoFill

    override func prepareInterfaceForExtensionConfiguration() {
        // Reads only what is stored (no unlock, no identity store write): a vault on this iPhone is an offline vault,
        // a linked copy or a sealed account.
        let m = AutoFillModel(host: "", pick: { _, _ in }, cancel: {})
        let hasVault = m.signedIn
        embed(Themed {
            AutoFillConfigView(hasVault: hasVault, faceId: hasVault ? m.hasFaceId : true) { [weak self] in
                self?.extensionContext.completeExtensionConfigurationRequest()
            }
        })
    }

    // MARK: passkeys (iOS 17+, Passkeys.swift)

    override func prepareInterface(forPasskeyRegistration registrationRequest: ASCredentialRequest) {
        guard let req = registrationRequest as? ASPasskeyCredentialRequest else {
            extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.failed.rawValue))
            return
        }
        presentPasskey(.register(req))
    }

    /// The user picked "Passwords" in the sign-in sheet and a passkey request is active.
    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier],
                                        requestParameters: ASPasskeyCredentialRequestParameters) {
        presentPasskey(.assert(rp: requestParameters.relyingPartyIdentifier, clientDataHash: requestParameters.clientDataHash,
                               allowed: requestParameters.allowedCredentials, credentialID: nil))
    }

    /// The system already picked one passkey (QuickType); unlock, then sign.
    override func prepareInterfaceToProvideCredential(for credentialRequest: ASCredentialRequest) {
        if let req = credentialRequest as? ASPasswordCredentialRequest,
           let id = req.credentialIdentity as? ASPasswordCredentialIdentity {
            presentList(page: Site.page(of: id.serviceIdentifier.identifier) ?? SitePage(host: "", path: ""),
                        recordIdentifier: id.recordIdentifier)
            return
        }
        guard let req = credentialRequest as? ASPasskeyCredentialRequest,
              let id = req.credentialIdentity as? ASPasskeyCredentialIdentity else {
            extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.failed.rawValue))
            return
        }
        presentPasskey(.assert(rp: id.relyingPartyIdentifier, clientDataHash: req.clientDataHash,
                               allowed: [id.credentialID], credentialID: id.credentialID))
    }

    override func provideCredentialWithoutUserInteraction(for credentialRequest: ASCredentialRequest) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }

    private func presentPasskey(_ op: PasskeyOp) {
        let m = PasskeyModel(
            op: op,
            completeRegistration: { [weak self] c in self?.extensionContext.completeRegistrationRequest(using: c) },
            completeAssertion: { [weak self] a in self?.extensionContext.completeAssertionRequest(using: a) },
            done: { [weak self] r in
                if case .failure(let e) = r { self?.extensionContext.cancelRequest(withError: e) }
            })
        passkeyModel = m
        let hosting = UIHostingController(rootView: Themed { PasskeySheet().environmentObject(m) })
        addChild(hosting)
        hosting.view.frame = view.bounds
        hosting.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(hosting.view)
        hosting.didMove(toParent: self)
        Task { await m.start() }
    }

    /// No silent fill: the vault is locked every time the extension starts.
    override func provideCredentialWithoutUserInteraction(for credentialIdentity: ASPasswordCredentialIdentity) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }
}

struct AFItem: Identifiable, Hashable {
    let id: String
    let title: String
    let user: String
    let password: String
    let urls: [String]
    var vaultId: String = ""
    /// The login's TOTP secret or otpauth URI, nil when it has none (PI-S07). Never logged.
    var totp: String? = nil
}

/// What a save request carries (iOS 26.2). The password is never logged.
struct AFSaveRequest {
    let user: String
    let password: String
    /// The request's own title, nil when it has none (the new login is then named after the registrable domain).
    let title: String?
}

@MainActor
final class AutoFillModel: ObservableObject {
    enum Phase: Equatable { case locked, password, loading, ready, error(String) }
    @Published var phase: Phase = .locked
    @Published var all: [AFItem] = []
    /// The vaults' usage records (one per vault), loaded with the logins.
    @Published var usages: [LoginUsage] = []
    @Published var wrongPassword = false
    @Published var searching = false
    @Published var query = ""
    @Published var faceIdFailed = false
    /// The list was opened with the password, not Face ID (PI-09b footer).
    @Published var unlockedWithPassword = false
    /// Face ID is offered for the offline vault until the first prompt says it is unavailable (no way to ask
    /// the keychain without prompting).
    @Published private var localFaceIdGone = false
    /// A password unlock of the offline vault died with the extension (Argon2 256 MiB): do not run it again
    /// unprompted, send the user to Face ID or the app.
    @Published var killedBefore = false

    enum Mode { case passwords, codes, save }
    /// `.codes` after prepareOneTimeCodeCredentialList: the sheet lists one-time codes (PI-S07). `.save` for a save
    /// request: the sheet asks before it overwrites a saved password (PI-S09).
    var mode: Mode = .passwords

    enum SaveStep: Equatable { case pick, confirm, done }
    /// The save request being handled (`.save` mode only).
    var saveRequest: AFSaveRequest?
    /// Ends the save request as saved (new login written, password updated and Done tapped, or nothing to change).
    var completeSave: (() -> Void)?
    @Published var saveStep: SaveStep = .confirm
    /// PI-09l: the logins saved for the site when none carries the request's user name.
    @Published var saveCandidates: [AFItem] = []
    /// The login PI-S09 asks about (PI-09l: the ticked row).
    @Published var saveTarget: AFItem?
    @Published var saving = false
    /// The error state is a failed save, not a failed unlock.
    @Published var saveFailed = false
    /// Hands the picked login's current code back (code mode only).
    var pickCode: ((String) -> Void)?

    /// QuickType pick: "<vaultId>/<itemId>" of the login to fill as soon as the vault opens.
    var wantedRecord: String?
    var isLocal: Bool
    let host: String
    /// The asking page's path ("" for an app or a bare domain); the sheet's host line is host + path.
    var path = ""
    let pick: (String, String) -> Void
    let cancel: () -> Void
    private let store = KeyStore()
    private let fetch: URLSessionFetch
    private let session: PassSession
    /// The unlocked session, held from unlock until a pick or Cancel so the use can be written (then locked).
    private var openSession: PassSession?
    private var finishing = false

    init(host: String, pick: @escaping (String, String) -> Void, cancel: @escaping () -> Void) {
        self.host = host; self.pick = pick; self.cancel = cancel
        let base = (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
        fetch = URLSessionFetch(base: base)
        session = PassSession.signedOut(fetch: fetch)
        isLocal = localExists(storage: GroupStorage.shared)
    }

    /// Signed in to Pass through Drive: Pass's own linked copy opens with the Face ID / passcode secret and
    /// there is no password to type (PI-09, linked).
    var isLinked: Bool { !isLocal && store.signInKind == .drive }
    var hasFaceId: Bool { isLocal ? !localFaceIdGone : (isLinked || store.faceIdEnabled) }
    var signedIn: Bool { isLocal || isLinked || store.sealed != nil }
    /// The linked copy is gone: show the "open Pass" message, nothing to retry here.
    @Published var linkedGone = false

    private static let localFaceCredential = "face-id"
    private static let openingKey = "autofill-local-password-open"
    private static var flags: UserDefaults? { UserDefaults(suiteName: GroupStorage.groupId) }

    var page: SitePage { SitePage(host: host, path: path) }
    private var unlockReason: String { mode == .save ? "Unlock Beebeeb Pass to save a password" : "Unlock Beebeeb Pass to fill a login" }
    var ranked: RankedSections {
        LoginRank.sections(all.map { RankInput(id: $0.id, vaultId: $0.vaultId, title: $0.title, urls: $0.urls) },
                           page: page, usage: usages)
    }
    var searchResults: [AFItem] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return q.isEmpty ? all : all.filter { $0.title.lowercased().contains(q) || $0.user.lowercased().contains(q) }
    }

    // MARK: host matching

    nonisolated static func host(of s: String) -> String? { Site.host(of: s) }

    /// Any saved URL matches the host (Site.match); kept for Passkeys.swift.
    nonisolated static func matches(_ urls: [String], host: String) -> Bool {
        urls.contains { Site.match(saved: $0, page: SitePage(host: host, path: "")) != nil }
    }

    // MARK: pick and cancel

    /// Records the use for this login and page in the login's own vault, locks, then hands the login back. The write
    /// never delays the fill by more than 1 s and a failure is silent.
    func choose(_ r: AFItem) {
        let (user, password) = (r.user, r.password)
        finish(r) { [weak self] in self?.pick(user, password) }
    }

    /// Code mode: the code is read at the tap, so the value handed back is the one the row showed (or the next).
    func chooseCode(_ r: AFItem) {
        guard let c = codeState(r, now: .now) else { return }
        let code = c.code
        finish(r) { [weak self] in self?.pickCode?(code) }
    }

    private func finish(_ r: AFItem, deliver: @escaping @MainActor () -> Void) {
        guard !finishing else { return }
        finishing = true
        let s = openSession; openSession = nil
        guard let s, !host.isEmpty else { s?.lock(); deliver(); return }
        var u = usages.first { $0.vaultId == r.vaultId } ?? LoginUsage(vaultId: r.vaultId)
        u.record(itemId: r.id, page: page)
        let (usage, vault) = (u, r.vaultId)
        let gate = FillGate()
        let fire: @Sendable () -> Void = {
            Task { @MainActor in if gate.fire() { deliver() } }
        }
        DispatchQueue.global(qos: .userInitiated).async {
            usage.save(session: s, vaultId: vault)
            s.lock()
            fire()
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + 1, execute: fire)
    }

    // MARK: one-time codes (PI-S07)

    func codeState(_ r: AFItem, now: Date) -> TotpState? {
        guard let secret = r.totp, !secret.isEmpty else { return nil }
        return try? totpState(secretOrUri: secret, unixSecs: UInt64(max(0, now.timeIntervalSince1970)))
    }

    /// Logins with a code that match the page (Site.match, `.page` or `.site`): last used on this host first, then title.
    var codeLogins: [AFItem] {
        all.filter { r in
            r.totp?.isEmpty == false && r.urls.contains { Site.match(saved: $0, page: page) != nil }
        }.sorted { a, b in
            let (da, db) = (lastUse(a), lastUse(b))
            if da != db { return (da ?? .distantPast) > (db ?? .distantPast) }
            let c = a.title.localizedCaseInsensitiveCompare(b.title)
            return c == .orderedSame ? a.user < b.user : c == .orderedAscending
        }
    }

    /// Search covers every login with a code.
    var codeSearchResults: [AFItem] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return all.filter { $0.totp?.isEmpty == false }
            .filter { q.isEmpty || $0.title.lowercased().contains(q) || $0.user.lowercased().contains(q) }
    }

    private func lastUse(_ r: AFItem) -> Date? {
        usages.first { $0.vaultId == r.vaultId }?.lastUsed(itemId: r.id, host: host)
    }

    // MARK: save request (PI-S09, S09b, 09l)

    /// How well a login's saved websites match the asking page: nil none, 0 same site, above 0 this page (more specific, higher).
    private func siteScore(_ r: AFItem) -> Int? {
        let pg = page
        return r.urls.compactMap { u -> Int? in
            switch Site.match(saved: u, page: pg) {
            case .page(let specificity)?: return specificity + 1
            case .site?: return 0
            case nil: return nil
            }
        }.max()
    }

    /// Runs once the vault is open. No login for the site: saved as a new login. The password is already saved: nothing
    /// written. A login with the request's user name: PI-S09. Several logins and none with that name: PI-09l first.
    private func resolveSave(_ req: AFSaveRequest) {
        var scored: [(item: AFItem, score: Int)] = []
        for r in all { if let n = siteScore(r) { scored.append((r, n)) } }
        scored.sort { a, b in
            if a.score != b.score { return a.score > b.score }
            return a.item.title.localizedCaseInsensitiveCompare(b.item.title) == .orderedAscending
        }
        let matches: [AFItem] = scored.map { $0.item }
        guard !matches.isEmpty else { saveNew(req); return }
        let named: [AFItem] = req.user.isEmpty ? matches : matches.filter { $0.user.caseInsensitiveCompare(req.user) == .orderedSame }
        if named.contains(where: { $0.password == req.password }) { endSave(); return }
        if let t = named.first, !req.user.isEmpty || matches.count == 1 {
            saveTarget = t; saveStep = .confirm
        } else if matches.count > 1 {
            saveCandidates = matches; saveTarget = matches.first; saveStep = .pick
        } else {
            saveNew(req)   // one login for the site, under another user name: a second account, nothing is overwritten
        }
    }

    /// PI-09l's button: on to the question for the ticked login.
    /// PI-09l "New": a fresh generated password replaces the request's (in memory; never logged).
    func regenerateNewPassword() {
        guard let req = saveRequest else { return }
        let spec = GeneratorSpec(length: 20, lowercase: true, uppercase: true, digits: true, symbols: true)
        if let p = try? generatePassword(spec: spec) { saveRequest = AFSaveRequest(user: req.user, password: p, title: req.title) }
    }

    /// Rough strength of the request's password: length x log2(character classes in use).
    var newPasswordBits: Int {
        let p = saveRequest?.password ?? ""
        var pool = 0
        if p.contains(where: { $0.isLowercase }) { pool += 26 }
        if p.contains(where: { $0.isUppercase }) { pool += 26 }
        if p.contains(where: { $0.isNumber }) { pool += 10 }
        if p.contains(where: { !$0.isLetter && !$0.isNumber }) { pool += 33 }
        return pool == 0 ? 0 : Int(Double(p.count) * log2(Double(pool)))
    }

    func confirmPick() { if saveTarget != nil { saveStep = .confirm } }

    /// PI-S09 Update: the new password goes into that login through the merged save; the old one stays as the previous revision.
    func updateSaved() async {
        guard let req = saveRequest, let target = saveTarget, let s = openSession, !saving else { return }
        saving = true
        let password = req.password
        let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
            Result { try Self.writePassword(s, target: target, password: password) }
        }.value
        saving = false
        switch result {
        case .success: s.lock(); openSession = nil; saveStep = .done
        case .failure(let e): failSave(e)
        }
    }

    /// PI-S09b Done, and every save that needs no question: lock, then end the request as saved.
    func endSave() {
        openSession?.lock(); openSession = nil
        completeSave?()
    }

    private func saveNew(_ req: AFSaveRequest) {
        guard let s = openSession else { return }
        phase = .loading
        let pg = page
        Task {
            let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
                Result { try Self.writeNew(s, req: req, page: pg) }
            }.value
            switch result {
            case .success:
                await PasskeyIdentities.sync(session: s)   // QuickType offers the new login
                endSave()
            case .failure(let e): failSave(e)
            }
        }
    }

    private func failSave(_ e: Error) {
        openSession?.lock(); openSession = nil
        saveFailed = true
        phase = .error(AppModelMessage.text(e))
    }

    nonisolated private static func writePassword(_ s: PassSession, target: AFItem, password: String) throws {
        guard var r = try PasskeyModel.rows(s).first(where: { $0.vault == target.vaultId && $0.id == target.id }) else {
            throw PassFfiError.Failed(message: "This login is no longer in your vault.")
        }
        var fields = r.item["fields"] as? [[String: Any]] ?? []
        if let i = fields.firstIndex(where: { $0["name"] as? String == "password" }) { fields[i]["value"] = password }
        else { fields.append(["id": newId(), "name": "password", "kind": "hidden", "value": password]) }
        r.item["fields"] = fields
        r.item["updated"] = Int64(Date().timeIntervalSince1970 * 1000)
        guard let j = PasskeyModel.json(r.item) else { throw PassFfiError.Failed(message: "Something went wrong.") }
        _ = try s.saveItemMerged(vaultId: r.vault, itemId: r.id, itemJson: j)
    }

    /// Title: the request's own, else the registrable domain. Website: the page (host and path).
    nonisolated private static func writeNew(_ s: PassSession, req: AFSaveRequest, page: SitePage) throws {
        guard let vault = try Decode.vaults(try s.listVaults()).first else {
            throw PassFfiError.Failed(message: "No vault to save the login in.")
        }
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let site = Site.registrableDomain(page.host) ?? page.host
        let item: [String: Any] = [
            "v": 2, "type": "login", "title": req.title ?? (site.isEmpty ? "Login" : site),
            "fields": [["id": newId(), "name": "username", "kind": "text", "value": req.user],
                       ["id": newId(), "name": "password", "kind": "hidden", "value": req.password]],
            "sections": [], "urls": page.host.isEmpty ? [] : [page.label], "notes": "", "tags": [], "favorite": false,
            "pinned": false, "passkeys": [], "attachments": [], "created": now, "updated": now,
        ]
        guard let j = PasskeyModel.json(item) else { throw PassFfiError.Failed(message: "Something went wrong.") }
        _ = try s.saveItemMerged(vaultId: vault.id, itemId: newId(), itemJson: j)
    }

    #if DEBUG
    /// Preview leg `PI-S09-save`: opens the offline vault the driver made, then runs the save request for real.
    func debugOpenLocal(password: String) async { await openLocal(secret: nil, password: password) }
    #endif

    /// Cancel: lock, then end the request.
    func close() {
        openSession?.lock(); openSession = nil
        cancel()
    }

    // MARK: unlock

    func start() async {
        saveFailed = false
        if isLocal { await startLocal(); return }
        if isLinked { await unlockLinked(); return }
        if !signedIn { phase = .error("Open Beebeeb Pass and sign in first."); return }
        if hasFaceId { await unlockWithFaceId() } else { phase = .password }
    }

    func unlockWithFaceId() async {
        if isLocal { await unlockLocalWithFaceId(); return }
        if isLinked { await unlockLinked(); return }
        guard let sealedBio = store.sealedBio, let sealedSession = store.sealedSession else { phase = .password; return }
        phase = .locked; faceIdFailed = false
        let secret: String
        do { secret = try await store.faceIdSecret(reason: unlockReason) }
        catch { faceIdFailed = true; return }
        await open(sealed: sealedBio, password: secret, sealedSession: sealedSession)
    }

    /// Linked mode: one secret read (Face ID, the system offers the passcode), same `open` path as Face ID.
    private func unlockLinked() async {
        guard let sealed = store.sealedLinked, let sealedSession = store.sealedSession else { markLinkedGone(); return }
        phase = .locked; faceIdFailed = false; linkedGone = false
        switch await store.linkedSecret(reason: unlockReason) {
        case .secret(let secret): await open(sealed: sealed, password: secret, sealedSession: sealedSession)
        case .cancelled, .failed: faceIdFailed = true
        case .gone: markLinkedGone()
        }
    }

    private func markLinkedGone() {
        linkedGone = true
        phase = .error("Pass couldn't read the vault on this iPhone, so nothing was filled. Open Pass to check it, then try again.")
    }

    func unlock(password: String) async {
        unlockedWithPassword = !isLinked
        if isLinked { await unlockLinked(); return }
        if isLocal { await unlockLocal(password: password); return }
        guard let sealed = store.sealed, let sealedSession = store.sealedSession else { return }
        await open(sealed: sealed, password: password, sealedSession: sealedSession)
    }

    // MARK: offline vault (no network, no account)

    private func startLocal() async {
        if Self.flags?.bool(forKey: Self.openingKey) == true {
            // The last password unlock never finished: the system most likely killed the extension for memory.
            Self.flags?.removeObject(forKey: Self.openingKey)
            killedBefore = true
            phase = .error("Pass ran out of memory unlocking with your password. Use Face ID or open Beebeeb Pass.")
            return
        }
        await unlockLocalWithFaceId()
    }

    private func unlockLocalWithFaceId() async {
        phase = .locked; faceIdFailed = false; killedBefore = false
        switch await store.localFaceIdSecretResult(reason: unlockReason) {
        case .secret(let secret):
            await openLocal(secret: secret, password: nil)
        case .cancelled, .failed:
            faceIdFailed = true
        case .unavailable:
            localFaceIdGone = true; phase = .password
        }
    }

    private func unlockLocal(password: String) async {
        Self.flags?.set(true, forKey: Self.openingKey)
        await openLocal(secret: nil, password: password)
        Self.flags?.removeObject(forKey: Self.openingKey)
    }

    private func openLocal(secret: Data?, password: String?) async {
        let f = fetch
        let wasPassword = phase == .password
        wrongPassword = false
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            var opened: PassSession?
            do {
                let s: PassSession
                if let secret {
                    s = try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f,
                                                        credential: Self.localFaceCredential, secret: secret)
                } else {
                    s = try PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: password ?? "")
                }
                opened = s
                return .success(Loaded(items: try Self.logins(s), usages: try Self.loadUsages(s), session: s))
            } catch { opened?.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l): load(l)
        case .failure(let e):
            let m = AppModelMessage.text(e)
            if wasPassword && (m == "Wrong email or password." || m.contains("wrong_password")) { wrongPassword = true; phase = .password }
            else if secret != nil { localFaceIdGone = true; phase = .password }   // the secret no longer opens the vault
            else { phase = .error(m) }
        }
    }

    private func load(_ l: Loaded) {
        all = l.items; usages = l.usages; openSession = l.session; phase = .ready
        if mode == .save, let req = saveRequest { resolveSave(req) } else { fillWanted() }
    }

    /// A QuickType pick fills the login its record names at once; a missing record leaves the suggestion list.
    private func fillWanted() {
        guard let w = wantedRecord else { return }
        wantedRecord = nil
        if let r = all.first(where: { "\($0.vaultId)/\($0.id)" == w }) { choose(r) }
    }

    private struct Loaded: @unchecked Sendable { var items: [AFItem]; var usages: [LoginUsage]; var session: PassSession }

    nonisolated private static func loadUsages(_ s: PassSession) throws -> [LoginUsage] {
        try Decode.vaults(try s.listVaults()).map { LoginUsage.load(session: s, vaultId: $0.id) }
    }

    nonisolated private static func logins(_ s: PassSession) throws -> [AFItem] {
        var out: [AFItem] = []
        for v in try Decode.vaults(try s.listVaults()) {
            for row in try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id) where row.item.type == "login" {
                out.append(AFItem(id: row.id, title: row.item.title, user: row.item.username ?? "",
                                  password: row.item.password ?? "", urls: row.item.urls, vaultId: row.vaultId,
                                  totp: row.item.totp?.isEmpty == false ? row.item.totp : nil))
            }
        }
        return out.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
    }

    private func open(sealed: Data, password: String, sealedSession: Data) async {
        let s = session, device = store.deviceId
        wrongPassword = false
        let wasPassword = phase == .password
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            do {
                try s.unlockPassword(sealed: sealed, password: password, sealedSession: sealedSession, deviceId: device)
                return .success(Loaded(items: try Self.logins(s), usages: try Self.loadUsages(s), session: s))
            } catch { s.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l): load(l)
        case .failure(let e):
            let m = AppModelMessage.text(e)
            if wasPassword && m == "Wrong email or password." { wrongPassword = true; phase = .password }
            else if m.contains("offline") || m.contains("Network") || m.contains("network") { phase = .error(m) }
            else { phase = .error(m) }
        }
    }
}

/// Lets the fill happen once, by whichever of the usage write and the 1 s timer finishes first.
private final class FillGate: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false
    func fire() -> Bool { lock.lock(); defer { lock.unlock() }; if done { return false }; done = true; return true }
}

enum AppModelMessage {
    static func text(_ e: Error) -> String {
        let raw: String
        switch e {
        case PassFfiError.Failed(let m): raw = m
        case FetchError.Network(let m): raw = m
        default: raw = "\(e)"
        }
        if raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") { return "Wrong email or password." }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return "You're offline. Check your connection and try again."
        }
        return raw.isEmpty ? "Something went wrong." : raw
    }
}

// MARK: shared sheet pieces (also used by Passkeys.swift)

/// Rounded icon tile; sized with the text, not a fixed point size.
/// A section header in the system's small style (the frames' small caps), not the large bold default.
struct AFHeader: View {
    @Environment(\.theme) private var t
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(.footnote.weight(.regular)).foregroundStyle(t.textSecondary).textCase(.uppercase)
    }
}

/// The "Search all ..." field the frames draw as a row: under the list while idle (a tap opens search), above the
/// results with the keyboard once searching. The sheet keeps its Cancel / Pass / host header either way.
struct AFSearchField: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t
    @FocusState private var focused: Bool
    let prompt: String
    let active: Bool

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(t.textSecondary)
            if active {
                // PI-09e draws no clear button: the Search key on an empty field goes back to the suggestions.
                TextField(prompt, text: $m.query).focused($focused).submitLabel(.search)
                    .onSubmit { if m.query.isEmpty { m.searching = false } }
                    .accessibilityIdentifier("af-search")
            } else {
                Text(prompt).foregroundStyle(t.textSecondary)
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .background(active ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))   // idle: the frames' muted field
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(active ? t.accent : t.cardBorder, lineWidth: active ? 1.5 : 1))
        .contentShape(Rectangle())
        .onTapGesture { if !active { m.searching = true } }
        .accessibilityAddTraits(active ? [] : .isButton)
        .modifier(AFSearchRow(active: active))
        .onAppear { if active { focused = true } }
    }
}

private struct AFSearchRow: ViewModifier {
    let active: Bool
    func body(content: Content) -> some View {
        if active { content.padding(.horizontal, 20).padding(.vertical, 8) }
        else { content.listRowInsets(EdgeInsets()).listRowBackground(Color.clear) }
    }
}

struct AFTile<Content: View>: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 34
    private let radius: CGFloat
    private let content: Content
    init(side: CGFloat, radius: CGFloat = Radius.lg, @ViewBuilder content: () -> Content) {
        _side = ScaledMetric(wrappedValue: side, relativeTo: .body)
        self.radius = radius
        self.content = content()
    }
    var body: some View {
        content.frame(width: side, height: side)
            .background(t.tile, in: RoundedRectangle(cornerRadius: radius))
            .accessibilityHidden(true)
    }
}

/// The sheet's two-line title block: icon tile, big title, secondary line.
struct AFMessage: View {
    @Environment(\.theme) private var t
    let symbol: String
    let title: String
    let text: String
    var titleId: String? = nil
    var textId: String? = nil
    var danger = false
    var offlineBadge = false
    var body: some View {
        VStack(spacing: 10) {
            AFTile(side: 56, radius: Radius.xl) {
                Image(systemName: symbol).font(.title2).foregroundStyle(danger ? Color.red : Color.primary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(danger ? Color.red.opacity(0.14) : Color.clear)
            }
            Text(title).font(.title2.weight(.semibold)).multilineTextAlignment(.center).padding(.top, 8)
                .accessibilityIdentifier(titleId ?? "")
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .accessibilityIdentifier(textId ?? "")
            if offlineBadge {
                Label("Offline", systemImage: "icloud.slash").font(.footnote.weight(.semibold))
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(t.tile, in: Capsule()).padding(.top, 4)
            }
        }
        .padding(.horizontal, 28).padding(.top, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

// MARK: views (PI-09 .. PI-09f)

struct AutoFillSheet: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t
    @State private var password = ""

    var body: some View {
        NavigationStack {
            content
                .navigationTitle("Pass")
                .navigationSubtitle(m.page.label)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    // PI-S09b has no Cancel: the password is saved, Done ends the request.
                    if !(m.mode == .save && m.phase == .ready && m.saveStep == .done) {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Cancel") { m.close() }.accessibilityIdentifier("af-cancel")
                        }
                    }
                }
        }
    }

    @ViewBuilder private var content: some View {
        switch m.phase {
        case .locked, .loading: locked
        case .password: passwordEntry
        case .ready:
            switch m.mode {
            case .codes: codes
            case .save: AFSaveBody()
            case .passwords: list
            }
        case .error(let msg): errorView(msg)
        }
    }

    // PI-09: locked
    private var locked: some View {
        AFMessage(symbol: "lock", title: m.isLocal ? "Unlock Pass" : "Pass is locked",
                  text: m.mode == .save
                      ? "Unlock to save the password for this site in Pass."
                      : m.mode == .codes
                      ? "Unlock to see the one-time codes saved for this site. Nothing is filled until you pick one."
                      : m.isLocal
                      ? "Use Face ID, or open Beebeeb Pass and unlock it with your password. Nothing is filled until you pick a login."
                      : "Unlock to see the logins saved for this site. Nothing is filled until you pick one.",
                  titleId: "af-locked", offlineBadge: m.isLocal)
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    PrimaryButton(title: m.isLocal ? "Use Face ID" : "Unlock with Face ID", systemImage: "faceid",
                                  busy: m.phase == .loading, id: "af-face-id") {
                        Task { await m.unlockWithFaceId() }
                    }
                    if !m.isLinked && !m.isLocal {
                        Button("Use password") { m.phase = .password }.font(.headline).foregroundStyle(.primary)
                            .padding(.vertical, 8).accessibilityIdentifier("af-use-password")
                    }
                }
                .padding(.horizontal, 20).padding(.bottom, 8)
            }
    }

    private var passwordEntry: some View {
        VStack(spacing: 14) {
            Text("Enter your password").font(.title2.weight(.semibold)).padding(.top, 20)
            BBField(label: "Password", icon: "lock", text: $password, secure: true, id: "af-password",
                    onSubmit: { Task { await m.unlock(password: password) } }) { EmptyView() }
            if m.wrongPassword { ErrorLine(text: "Wrong password. Try again.") }
            PrimaryButton(title: "Unlock", id: "af-unlock") { Task { await m.unlock(password: password) } }
            if m.hasFaceId {
                Button("Use Face ID") { Task { await m.unlockWithFaceId() } }.font(.headline)
            }
            Spacer()
        }
        .padding(.horizontal, 20)
    }

    // PI-S08 / S08b / 09d / 09e: ranked sections, then search over the whole vault
    private var list: some View {
        VStack(spacing: 0) {
        if m.searching || !m.query.isEmpty { AFSearchField(prompt: "Search all logins", active: true) }
        List {
            if m.searching || !m.query.isEmpty {
                let r = m.searchResults
                Section {
                    ForEach(r) { row($0) }
                } header: {
                    AFHeader("\(r.count) results")
                } footer: {
                    Text("Picking one fills it into \(m.host.isEmpty ? "this site" : m.host). Search runs on this iPhone.")
                }
            } else {
                let rk = m.ranked
                let byId = Dictionary(m.all.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
                if rk.best.isEmpty && rk.recent.isEmpty && rk.other.isEmpty {
                    Section {
                        VStack(spacing: 8) {
                            AFTile(side: 52, radius: Radius.xl) { Image(systemName: "magnifyingglass").font(.title3) }
                            Text("Nothing saved for this site").font(.title3.weight(.semibold))
                                .accessibilityIdentifier("af-empty")
                            Text("Pass has no login for \(m.host.isEmpty ? "this site" : m.host). You can still pick one from your vault.")
                                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        }
                        .frame(maxWidth: .infinity).padding(.vertical, 12)
                    }
                } else {
                    rankedSection("Best match", rk.best, byId, showUsed: false)
                    rankedSection("Recently used here", rk.recent, byId, showUsed: true)
                    rankedSection("Other logins for \(rk.site)", rk.other, byId, showUsed: false)
                }
                // PI-S08: the search field sits under the list, the footer line under it.
                Section { AFSearchField(prompt: "Search all logins", active: false) } footer: {
                    Label { Text("Unlocked with \(m.unlockedWithPassword ? "your password" : "Face ID"). Pass only sees this site.") }
                        icon: { Image(systemName: "checkmark").foregroundStyle(t.green) }.font(.footnote)
                }
            }
        }
        .listStyle(.insetGrouped)
        }
        .background(t.bg)   // PI-09e: one sheet colour behind the search field and the list
        .textInputAutocapitalization(.never).autocorrectionDisabled()
    }

    @ViewBuilder private func rankedSection(_ title: String, _ rows: [RankedRow], _ byId: [String: AFItem],
                                            showUsed: Bool) -> some View {
        let items = rows.compactMap { r in byId[r.id].map { ($0, r) } }
        if !items.isEmpty {
            Section {
                ForEach(items, id: \.0.id) { item, r in
                    row(item, used: showUsed ? r.lastUsed.map { LoginRank.usedLabel($0, now: .now) } : nil, chip: r.chipHost)
                }
            } header: { AFHeader(title) }
        }
    }

    private func row(_ r: AFItem, used: String? = nil, chip: String? = nil) -> some View {
        Button { m.choose(r) } label: {
            HStack(spacing: 12) {
                AFTile(side: 34) { Text(String(r.title.prefix(1)).uppercased()).font(.subheadline.weight(.semibold)) }
                VStack(alignment: .leading, spacing: 2) {
                    Text(r.title).font(.callout.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
                    Text(r.user).font(.caption.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1).minimumScaleFactor(0.8)
                }
                .layoutPriority(1)
                Spacer(minLength: 4)
                if let used { Text(used).font(.caption).foregroundStyle(t.textSecondary).lineLimit(1).fixedSize() }
                if let chip {
                    Text(chip).font(.caption2.monospaced().weight(.medium)).lineLimit(1)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
                }
                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityIdentifier("af-row-\(r.title)")
        .listRowBackground(t.card)   // PI-S08: a half-height sheet greys the system row fill
    }

    // PI-S07: one-time codes. Rows tick every second off the clock; a code is only ever on screen, never logged.
    private var codes: some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let searching = m.searching || !m.query.isEmpty
            let rows = searching ? m.codeSearchResults : m.codeLogins
            VStack(spacing: 0) {
            if searching { AFSearchField(prompt: "Search all one-time codes", active: true) }
            List {
                if rows.isEmpty {
                    Section {
                        VStack(spacing: 8) {
                            AFTile(side: 52, radius: Radius.xl) { Image(systemName: "magnifyingglass").font(.title3) }
                            Text("No one-time codes for this site").font(.title3.weight(.semibold))
                                .accessibilityIdentifier("af-codes-empty")
                            Text("Search to pick a code from another login.")
                                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        }
                        .frame(maxWidth: .infinity).padding(.vertical, 12)
                    }
                } else {
                    Section {
                        ForEach(rows) { codeRow($0, now: ctx.date) }
                    } header: {
                        AFHeader(searching ? "\(rows.count) results"
                                   : "One-time codes for \(Site.registrableDomain(m.host) ?? m.host)")
                    }
                }
                Section {
                    if !searching { AFSearchField(prompt: "Search all one-time codes", active: false) }
                } footer: { Text("Tap a code to fill it. Codes change every 30 seconds.").font(.footnote) }
            }
            .listStyle(.insetGrouped)
            }
            .background(t.bg)
        }
        .textInputAutocapitalization(.never).autocorrectionDisabled()
    }

    @ViewBuilder private func codeRow(_ r: AFItem, now: Date) -> some View {
        if let c = m.codeState(r, now: now) {
            Button { m.chooseCode(r) } label: {
                HStack(spacing: 12) {
                    AFTile(side: 34) { Text(String(r.title.prefix(1)).uppercased()).font(.subheadline.weight(.semibold)) }
                    VStack(alignment: .leading, spacing: 2) {
                        (Text(r.title) + Text(" \u{00B7} \(r.user)").foregroundStyle(t.textSecondary)).font(.body.weight(.medium)).lineLimit(1)
                        Text(AFCode.grouped(c.code)).font(.body.monospaced().weight(.medium))
                            .accessibilityIdentifier("af-code-\(r.title)-\(r.user)")
                    }
                    Spacer()
                    AFRing(remaining: Int(c.remaining), period: Int(c.period))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityIdentifier("af-row-\(r.title)-\(r.user)")
            .listRowBackground(t.card)   // PI-S07: as PI-S08
        }
    }

    // PI-09f
    private func errorView(_ msg: String) -> some View {
        AFMessage(symbol: "info.circle", title: m.saveFailed ? "Couldn't save the password" : "Couldn't open your vault",
                  text: msg, textId: "af-error", danger: true)
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    if m.linkedGone {
                        EmptyView()
                    } else if m.killedBefore && m.hasFaceId {
                        PrimaryButton(title: "Use Face ID", id: "af-retry") { Task { await m.unlockWithFaceId() } }
                    } else if m.signedIn {
                        PrimaryButton(title: "Try again", id: "af-retry") { Task { await m.start() } }
                    }
                    Button("Cancel") { m.close() }.font(.headline).foregroundStyle(.primary).padding(.vertical, 8)
                        .accessibilityIdentifier("af-error-cancel")
                }
                .padding(.horizontal, 20).padding(.bottom, 8)
            }
    }
}

// MARK: update password (PI-S09, S09b, 09l). The app shows the same content through the Debug preview.

/// The body of the sheet for a save request once the vault is open: pick a login (PI-09l), the question (PI-S09), the
/// result (PI-S09b). No password is ever on screen.
struct AFSaveBody: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t

    private var site: String { m.host.isEmpty ? "this site" : m.host }

    var body: some View {
        switch m.saveStep {
        case .pick: pick
        case .confirm: confirm
        case .done: done
        }
    }

    // PI-S09
    private var confirm: some View {
        List {
            Section {
                if let r = m.saveTarget { loginRow(r, ticked: false) }
            } header: {
                heading("Update saved password for \(site)?", "This site changed the password for this login.", id: "af-update-title")
            } footer: {
                Text("The old password stays in the login's history.")
            }
        }
        .listStyle(.insetGrouped)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 8) {
                PrimaryButton(title: "Update", busy: m.saving, id: "af-update") { Task { await m.updateSaved() } }
                Button("Not now") { m.close() }.font(.headline).foregroundStyle(.primary)
                    .padding(.vertical, 8).disabled(m.saving).accessibilityIdentifier("af-not-now")
            }
            .padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    // PI-S09b
    private var done: some View {
        VStack(spacing: 10) {
            AFTile(side: 56, radius: Radius.xl) {
                Image(systemName: "checkmark").font(.title2).foregroundStyle(t.green)
                    .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.green.opacity(0.16))
            }
            Text("Password updated").font(.title2.weight(.semibold)).multilineTextAlignment(.center).padding(.top, 8)
                .accessibilityIdentifier("af-updated")
            if let r = m.saveTarget {
                Text("\(r.title)\(r.user.isEmpty ? "" : " \u{00B7} \(r.user)") now uses the new password. The old one is kept in its history.")
                    .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
            }
        }
        .padding(.horizontal, 28).padding(.top, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .safeAreaInset(edge: .bottom) {
            PrimaryButton(title: "Done", id: "af-update-done") { m.endSave() }.padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    // PI-09l: the logins saved for the site; the ticked one is the one PI-S09 asks about
    private var pick: some View {
        List {
            Section {
                ForEach(m.saveCandidates) { r in
                    Button { m.saveTarget = r } label: { loginRow(r, ticked: m.saveTarget == r) }
                        .buttonStyle(.plain).accessibilityIdentifier("af-pick-\(r.title)")
                        .accessibilityAddTraits(m.saveTarget == r ? .isSelected : [])
                }
            } header: {
                heading("Change password for \(site)", "Pick the saved login to update.", id: "af-pick-title")
            }
            if m.saveRequest != nil {
                // PI-09l draws the field as its own box, the strength line under it on the sheet, and the header in
                // sentence case (not AFHeader's small caps).
                Section {
                    HStack {
                        Text(m.saveRequest?.password ?? "").font(.callout.monospaced()).lineLimit(1).minimumScaleFactor(0.6)
                            .accessibilityIdentifier("af-new-password")
                        Spacer(minLength: 8)
                        Button { m.regenerateNewPassword() } label: {
                            HStack(spacing: 5) {
                                Image(systemName: "arrow.clockwise").foregroundStyle(t.textSecondary)
                                Text("New").foregroundStyle(t.text)
                            }
                            .font(.footnote.weight(.medium))
                            .padding(.horizontal, 10).padding(.vertical, 6).background(t.tile, in: Capsule())
                        }.buttonStyle(.plain).accessibilityIdentifier("af-new-generate")
                    }
                } header: {
                    Text("New password").font(.footnote).foregroundStyle(t.textSecondary).textCase(nil)
                } footer: {
                    let b = m.newPasswordBits
                    let lit = b >= 100 ? 4 : b >= 75 ? 3 : b >= 50 ? 2 : 1
                    HStack(spacing: 6) {
                        ForEach(1...4, id: \.self) { i in
                            Capsule().fill(i <= lit ? (b >= 50 ? t.green : t.red) : t.tile).frame(height: 4)
                        }
                        Text("\(b >= 100 ? "Very strong" : b >= 75 ? "Strong" : b >= 50 ? "Fair" : "Weak") \u{00B7} \(b) bits")
                            .font(.footnote).foregroundStyle(t.textSecondary).lineLimit(1).fixedSize().padding(.leading, 4)
                    }
                    .listRowInsets(EdgeInsets(top: 10, leading: 2, bottom: 0, trailing: 2))
                }
            }
        }
        .listStyle(.insetGrouped)
        .safeAreaInset(edge: .bottom) {
            PrimaryButton(title: "Use and update the login", id: "af-pick-continue") { m.confirmPick() }
                .disabled(m.saveTarget == nil).padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    private func heading(_ title: String, _ sub: String, id: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.headline).foregroundStyle(t.text).accessibilityIdentifier(id)
            Text(sub).font(.subheadline).foregroundStyle(t.textSecondary)
        }
        .textCase(nil).frame(maxWidth: .infinity, alignment: .leading)
        .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 10, trailing: 0))
    }

    private func loginRow(_ r: AFItem, ticked: Bool) -> some View {
        HStack(spacing: 12) {
            AFTile(side: 34) { Text(String(r.title.prefix(1)).uppercased()).font(.subheadline.weight(.semibold)) }
            VStack(alignment: .leading, spacing: 2) {
                Text(r.title).font(.body.weight(.medium)).lineLimit(1)
                Text(r.user).font(.footnote.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer()
            if ticked { Image(systemName: "checkmark").font(.body.weight(.medium)).accessibilityHidden(true) }
        }
        .contentShape(Rectangle())
    }
}

// MARK: one-time code pieces (PI-S07)

enum AFCode {
    /// "482913" -> "482 913", 8 digits 4 4; anything else as it is.
    static func grouped(_ code: String) -> String {
        guard code.count == 6 || code.count == 8 else { return code }
        let h = code.index(code.startIndex, offsetBy: code.count / 2)
        return code[..<h] + " " + code[h...]
    }
}

/// The seconds-left ring: a track, the time left as an arc, the number inside.
struct AFRing: View {
    @Environment(\.theme) private var t
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 30
    let remaining: Int
    let period: Int
    var body: some View {
        ZStack {
            Circle().stroke(t.separatorStrong, lineWidth: 2.5)
            Circle().trim(from: 0, to: period > 0 ? CGFloat(remaining) / CGFloat(period) : 0)
                .stroke(t.text, style: StrokeStyle(lineWidth: 2.5, lineCap: .round)).rotationEffect(.degrees(-90))
            Text("\(remaining)").font(.caption.weight(.semibold).monospacedDigit())
        }
        .frame(width: side, height: side)
        .accessibilityElement(children: .ignore).accessibilityLabel("\(remaining) seconds left")
        .accessibilityIdentifier("af-ring")
    }
}

// MARK: configuration screen (PI-S06, S06b)

/// What iOS shows once when Pass is turned on under AutoFill. Reads nothing secret, writes nothing; Done ends the request.
struct AutoFillConfigView: View {
    @Environment(\.theme) private var t
    let hasVault: Bool
    let faceId: Bool
    let done: () -> Void

    var body: some View {
        NavigationStack {
            VStack(spacing: Space.lg) {
                ZStack {
                    Circle().stroke(t.green, lineWidth: 3)
                    Image(systemName: "checkmark").font(.title.weight(.regular)).imageScale(.large).foregroundStyle(t.text)
                        .accessibilityHidden(true)
                }
                .frame(width: 112, height: 112).padding(.top, 48)
                Text("Beebeeb Pass is on").font(.largeTitle.bold()).multilineTextAlignment(.center)
                    .accessibilityIdentifier("af-config-title")
                Text("Tap a login field in Safari or another app, then pick a login. Nothing is filled until you do.")
                    .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                VStack(spacing: 0) {
                    if !hasVault {
                        configRow("key", "Set up Pass first",
                                  "Open Beebeeb Pass to sign in, or to make a vault on this iPhone. Your logins show up here after that.",
                                  id: "af-config-setup")
                        Divider().padding(.leading, 56)
                    }
                    configRow("faceid", faceId ? "Unlock with Face ID" : "Unlock with your password",
                              faceId ? "Pass asks for Face ID before it shows your logins. Your vault stays encrypted until then."
                                     : "Pass asks for your password before it shows your logins. Your vault stays encrypted until then.",
                              id: "af-config-unlock")
                }
                .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 1))
                .padding(.top, Space.sm)
                Spacer()
            }
            .padding(.horizontal, 20)
            .safeAreaInset(edge: .bottom) {
                PrimaryButton(title: "Done", id: "af-config-done", action: done).padding(.horizontal, 20).padding(.bottom, 8)
            }
            .navigationTitle("Pass").navigationBarTitleDisplayMode(.inline)
        }
    }

    private func configRow(_ symbol: String, _ title: String, _ text: String, id: String) -> some View {
        HStack(alignment: .center, spacing: 12) {   // PI-S06, S06b: the icon sits at the row's middle
            Image(systemName: symbol).font(.body).rotationEffect(.degrees(symbol == "key" ? 225 : 0)).frame(width: 32).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline.weight(.regular))
                Text(text).font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .accessibilityElement(children: .combine).accessibilityIdentifier(id)
    }
}
