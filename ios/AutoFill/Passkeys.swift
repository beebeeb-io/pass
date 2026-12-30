import BeebeebWide
import AuthenticationServices
import SwiftUI
import UIKit

/// Passkey provider (deployment target 26.0): register a passkey into the vault and sign in with
/// one (PI-09i). Unlocks like the password AutoFill (Face ID or the password), builds the WebAuthn request from the
/// system's `clientDataHash`, and lets the crates (`passkey_create`, `passkey_get`, `passkey_sign_assertion`) do
/// all crypto. `backed_up` (the BS flag) is always on: Apple requires BE and BS from every passkey provider
/// (developer.apple.com/forums/thread/742209) and iOS refuses the passkey without them. It does not say that this vault has a backup.

extension Data {
    var b64u: String {
        base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }
    init?(b64u s: String) {
        var t = s.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while t.count % 4 != 0 { t += "=" }
        self.init(base64Encoded: t)
    }
}

enum PasskeyOp {
    case register(ASPasskeyCredentialRequest)
    /// `credentialID` is set when the system already picked the passkey (QuickType); nil shows the list.
    case assert(rp: String, clientDataHash: Data, allowed: [Data], credentialID: Data?)

    var rp: String {
        switch self {
        case .register(let r): return (r.credentialIdentity as? ASPasskeyCredentialIdentity)?.relyingPartyIdentifier ?? ""
        case .assert(let rp, _, _, _): return rp
        }
    }
}

struct PasskeyCandidate: Identifiable, Hashable {
    let id: String          // credential id (base64url)
    let title: String
    let user: String
    let record: String      // the stored Passkey record, JSON
    var rp = ""
    var used: String? = nil // "Used 2 days ago" / "Never used"
    var vault = ""          // the login's vault and id: where the use is recorded after a sign-in (PI-18 Last used)
    var itemId = ""
}

@MainActor
final class PasskeyModel: ObservableObject {
    enum Phase: Equatable { case locked, handOver, loading, confirmRegister, pick, error(String) }
    /// F6: an error locks the vault and drops the candidates (their records hold the private keys).
    @Published var phase: Phase = .locked { didSet { if case .error = phase { dropUnlocked() } } }
    @Published var faceIdFailed = false
    @Published var candidates: [PasskeyCandidate] = []
    @Published var target = ""          // where a new passkey will be saved (a login title, or "New login")
    /// A login for this site exists in a vault the account owns (the target row is shown).
    @Published var matched = true
    /// F4: a login for this site in a vault someone else owns and shared with this account (editor or manager). Shown as
    /// its own row with the vault's name, never chosen unless tapped: the private key would sit in their vault.
    @Published var sharedTarget: (title: String, vault: String)?
    /// Where the new passkey goes (PI-O10b): the owned login, the shared login (picked by hand only) or a new login.
    enum RegisterInto: Equatable { case owned, shared, new }
    @Published var into: RegisterInto = .new
    /// "A new login" is the chosen target.
    var saveAsNew: Bool { into == .new }
    /// The rows `into` names, as "<vaultId>/<itemId>".
    private var ownedRef: String?
    private var sharedRef: String?
    /// The linked copy is gone: the "open Pass" message, nothing to retry here.
    @Published var linkedGone = false
    /// DEBUG stage (read by UI tests and the evidence script): "unlocked", "created flags=BE1BS1", "signed ...".
    @Published var stage = ""
    /// QuickType pick: the identity's record, "<vaultId>/<itemId>/<passkeyId>" (PasskeyIdentities.build). The passkey is
    /// looked up there first, in an item of any type; a record that is gone ends with credentialIdentityNotFound.
    var wantedRecord: String?
    /// The sheet opened from a page that asks for a passkey or a password (`prepareCredentialList(for:requestParameters:)`):
    /// "Use a password instead" hands the open session to the password list (PI-09i). No passkey for the site goes
    /// there at once. nil for a QuickType pick and a registration.
    var passwordFallback: ((PassSession?, String?) -> Void)?
    /// PI-09i draws "Use a password instead" under the button.
    /// The password logins saved for the rp (public fields only, no password): the list under the passkey section.
    @Published var passwords: [AFItem] = []
    var offersPasswords: Bool {
        #if DEBUG
        if ProcessInfo.processInfo.environment["BB_AUTOFILL_PREVIEW"] == "PI-09i" { return true }
        if ProcessInfo.processInfo.environment["BB_AUTOFILL_PREVIEW"] == "PK-TOP" { return true }
        #endif
        return passwordFallback != nil
    }

    let op: PasskeyOp
    let isLocal: Bool
    let done: (Result<Void, Error>) -> Void
    let completeRegistration: (ASPasskeyRegistrationCredential) -> Void
    let completeAssertion: (ASPasskeyAssertionCredential) -> Void
    private let store = KeyStore()
    let fetch: FillFetch
    private let account: PassSession
    private var live: PassSession?
    private var userVerified = false
    private static let localFaceCredential = "face-id"

    init(op: PasskeyOp,
         completeRegistration: @escaping (ASPasskeyRegistrationCredential) -> Void,
         completeAssertion: @escaping (ASPasskeyAssertionCredential) -> Void,
         done: @escaping (Result<Void, Error>) -> Void) {
        self.op = op; self.done = done
        self.completeRegistration = completeRegistration; self.completeAssertion = completeAssertion
        let base = (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
        let local = localExists(storage: GroupStorage.shared)
        fetch = FillFetch(base: base, ended: KeyStore().sessionEnded, known: local ? nil : PassKnown.load()?.state)
        account = PassSession.signedOut(fetch: fetch)
        isLocal = local
    }

    var rp: String { op.rp }
    /// Signed in to Pass through Drive (linked mode): the linked copy opens with the Face ID / passcode secret, no password.
    var isLinked: Bool { !isLocal && store.signInKind == .drive }
    var hasFaceId: Bool { isLocal ? true : (isLinked || store.faceIdEnabled) }
    var isRegister: Bool { if case .register = op { return true } else { return false } }
    /// The account name the new passkey is for (PI-O10 / O10b subtitle).
    var registerUser: String {
        if case .register(let r) = op, let id = r.credentialIdentity as? ASPasskeyCredentialIdentity { return id.userName }
        return ""
    }

    /// The request ended, by Cancel, with a passkey or with an error: iOS is told once.
    private var ended = false

    func cancel() {
        guard !ended else { return }
        ended = true
        let open = live; live = nil
        // A read may still hold the session: Cancel does not wait for it, and iOS lets the extension run until it is locked.
        if let open { AfterFill().run { open.lock() } }
        dropUnlocked()
        done(.failure(NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.userCanceled.rawValue)))
    }

    /// F6: locks the open vault and lets go of what was read from it (Cancel, an error, a dismissed sheet). Idempotent;
    /// "Use a password instead" has already handed `live` to the password list.
    func dropUnlocked() {
        unlockGuard.drop()
        live?.lock(); live = nil
        if !candidates.isEmpty { candidates = [] }
        if !passwords.isEmpty { passwords = [] }
    }

    /// Ends the request with one of the SDK's extension errors (ASExtensionErrors.h), after a lock.
    private func fail(_ code: ASExtensionError.Code) {
        guard !ended else { return }
        ended = true
        dropUnlocked()
        done(.failure(NSError(domain: ASExtensionErrorDomain, code: code.rawValue)))
    }

    /// "Use a password instead" (PI-09i): the open session goes to the password list, so it does not ask for Face ID again.
    /// `record` ("<vaultId>/<itemId>"): that login is filled at once on the same unlock; nil opens the list.
    func usePassword(record: String? = nil) {
        guard let fallback = passwordFallback else { return }
        let s = live; live = nil
        fallback(s, record)
    }

    /// The asking site may use this rp id (the crate's rule); the origin is the rp's own https origin, as in create/get.
    nonisolated static func rpAllowed(_ rp: String) -> Bool {
        !rp.isEmpty && passkeyRpIdAllowed(rpId: rp, origin: "https://" + rp)
    }

    // MARK: unlock

    /// The sealed copy of the item a QuickType pick names, read from the file while Face ID runs (ciphertext, no key).
    private var copyAhead: Task<ItemCache.Sealed?, Never>?

    func start() async {
        if !isLocal, copyAhead == nil, let ref = OneItem.Ref(record: wantedRecord) {
            copyAhead = Task.detached(priority: .userInitiated) { ItemCache.sealed(vaultId: ref.vault, itemId: ref.id) }
        }
        if !isLocal && !isLinked && store.sealed == nil { phase = .error(String(localized: "Open Pass and sign in first.")); return }
        if hasFaceId { await unlockWithFaceId() } else { noSecret = true; phase = .handOver }
    }

    /// Linked path for register and sign-in: one secret read (Face ID, the system offers the passcode), then `open`.
    private func unlockLinked() async {
        guard store.sealedLinked != nil, store.sealedSession != nil else { markLinkedGone(); return }
        phase = .locked; faceIdFailed = false; linkedGone = false
        switch await store.linkedSecret(reason: String(localized: "Unlock Pass to use a passkey")) {
        case .secret(var s):
            defer { s.resetBytes(in: 0..<s.count) }
            await open(secret: s, linked: true)
        case .cancelled, .failed: faceIdFailed = true
        case .gone: markLinkedGone()
        }
    }

    private func markLinkedGone() {
        linkedGone = true
        phase = .error(String(localized: "Pass couldn't read the vault on this \(BBDevice.word), so no passkey was used. Open Pass to check it, then try again."))
    }

    private var unlockGuard = UnlockGuard()
    /// No Face ID / passcode secret exists at all (never turned on in Pass, 73): only then "Turn on Face ID or passcode
    /// unlock in Pass" is true.
    @Published private(set) var noSecret = false

    func unlockWithFaceId() async {
        guard unlockGuard.enter() else { return }   // a tap just before the automatic prompt: one keychain read at a time
        defer { unlockGuard.leave() }
        if isLinked { await unlockLinked(); return }
        phase = .locked; faceIdFailed = false
        if isLocal {
            switch await store.localFaceIdSecretResult(reason: String(localized: "Unlock Pass to use a passkey")) {
            case .secret(var s):
                defer { s.resetBytes(in: 0..<s.count) }
                await open(secret: s)
            case .cancelled, .failed: faceIdFailed = true
            case .unavailable: noSecret = true; phase = .handOver
            }
        } else {
            guard store.sealedBio != nil, store.sealedSession != nil else { noSecret = true; phase = .handOver; return }
            do {
                var s = try await store.faceIdSecret(reason: String(localized: "Unlock Pass to use a passkey"))
                defer { s.resetBytes(in: 0..<s.count) }
                await open(secret: s)
            } catch { faceIdFailed = true }
        }
    }

    /// Opens with the Face ID or linked secret only; a password-format seal hands over to the app (no fallback).
    private func open(secret: Data, linked: Bool = false) async {
        guard !ended else { return }   // cancelled while Face ID was asked
        let since = unlockGuard.begin()
        phase = .loading
        let f = fetch, local = isLocal, acct = account, device = store.deviceId, ks = store
        let sealed = linked ? store.sealedLinked : store.sealedBio, sealedSession = store.sealedSession
        let result: Result<PassSession, Error> = await Task.detached(priority: .userInitiated) {
            do {
                if local {
                    return .success(try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f,
                                                                    credential: Self.localFaceCredential, secret: secret))
                }
                guard let sealed, let sealedSession else { throw PassFfiError.Failed(message: String(localized: "Open Pass and sign in first.")) }
                try f.unlock { try ks.unlockWithSecret(acct, slot: linked ? .linked : .bio, sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: device, passwordFallback: false) }
                VaultRowsCache.load(into: acct)   // with no network the copies still open
                acct.setPassState(state: f.planState)
                return .success(acct)
            } catch { return .failure(error) }
        }.value
        switch result {
        case .failure(let e):
            if linked { markLinkedGone() }
            else if isLocal || KeyStore.isWrongFormat(e) {
                #if DEBUG
                KeyStore.whyBox.text = "open failed: \(AppModelMessage.text(e))"
                #endif
                phase = .handOver
            }
            else { phase = .error(AppModelMessage.text(e)) }
        case .success(let s):
            guard unlockGuard.keep(s, since: since) else { phase = .locked; return }
            live = s; userVerified = true; stage = "unlocked"
            await afterUnlock(s)
        }
    }

    // MARK: after unlock

    private func afterUnlock(_ s: PassSession) async {
        do {
            switch op {
            case .register(let req):
                // The site's exclude list (iOS 18+): a passkey Pass already holds for it ends the request, nothing is saved.
                let excluded = Set((req.excludedCredentials ?? []).map(\.credentialID))
                let user = registerUser, host = rp, f = fetch
                let (hit, target, shared) = try await Task.detached { () -> (Bool, Row?, Row?) in
                    f.askIfEnded(s)   // somebody may have paid since the refusal
                    UnsavedLogins.flush(session: s)   // a password still waiting goes in before the passkey is written into its login
                    let rows = try Self.rows(s)
                    return (Self.holdsExcluded(rows, excluded: excluded), Self.registerTarget(rows, rp: host, user: user),
                            Self.sharedRegisterTarget(rows, rp: host, user: user))
                }.value
                guard !ended else { return }   // cancelled while the vaults were read
                if hit {
                    #if DEBUG
                    Self.record("excluded rp=\(host)")
                    #endif
                    stage = "excluded"
                    fail(.matchedExcludedCredential)
                    return
                }
                guard isLocal || PassKnown.canWrite else {
                    phase = .error(AppModelMessage.text(FetchError.Network(message: PassKnown.code)))
                    return
                }
                self.target = target?.title ?? String(localized: "New login for \(host)")
                matched = target != nil; ownedRef = target.map { "\($0.vault)/\($0.id)" }
                sharedTarget = shared.map { ($0.title, $0.vaultName) }; sharedRef = shared.map { "\($0.vault)/\($0.id)" }
                // The default is always a vault this account owns: its login for the site, else a new login.
                into = target != nil ? .owned : .new
                phase = .confirmRegister
            case .assert(let rp, _, let allowed, let credentialID):
                let want = wantedRecord
                // The pick names the item: only that one is read, and it signs at once. Anything unexpected reads the vaults.
                if let ref = OneItem.Ref(record: want), credentialID != nil {
                    let local = isLocal, ahead = copyAhead
                    let (named, pull): (PasskeyCandidate?, (OneItem.Reply, ItemCache.Sealed)?) = try await Task.detached(priority: .userInitiated) {
                        let copy = local ? nil : await ahead?.value
                        let (read, reply) = local ? (OneItem.local(s, ref), nil) : OneItem.account(s, copy)
                        if case .refused(let e) = read { throw e }
                        guard case .item(let json) = read, let item = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return (nil, nil) }
                        let row = Row(vault: ref.vault, id: ref.id, revision: 0, item: item)
                        return (Self.candidates([row], rp: rp, allowed: allowed, credentialID: credentialID, record: want).first, reply.flatMap { r in copy.map { (r, $0) } })
                    }.value
                    if let named { await sign(named, reply: pull); return }
                }
                let wantPasswords = passwordFallback != nil && credentialID == nil && want == nil, local = isLocal, f = fetch
                let (out, logins): ([PasskeyCandidate], [AFItem]) = try await Task.detached {
                    let rows = try Self.rows(s)
                    var named = Self.candidates(rows, rp: rp, allowed: allowed, credentialID: credentialID, record: want)
                    // The record's item moved (another vault, a re-import): the credential id still names the passkey.
                    if named.isEmpty, want != nil, credentialID != nil {
                        named = Self.candidates(rows, rp: rp, allowed: allowed, credentialID: credentialID, record: nil)
                    }
                    // "Used …": the last sign-in with this login on the relying party's host (written by `recordUse`).
                    let host = Site.host(of: rp) ?? rp
                    let usesKnown = local || (VaultRowsCache.save(from: s) && f.planState != .offline)   // the server answered
                    var usages: [String: LoginUsage] = [:]
                    for i in named.indices {
                        named[i].rp = rp
                        let v = named[i].vault
                        if usages[v] == nil { usages[v] = LoginUsage.load(session: s, vaultId: v) }
                        named[i].used = usages[v]?.lastUsed(itemId: named[i].itemId, host: host)
                            .map { LoginRank.usedLabel($0, now: .now) } ?? (usesKnown ? String(localized: "Never used") : nil)
                    }
                    // Two passkeys of one login: the last use belongs to the login, so it is not shown on either.
                    let itemCounts = Dictionary(grouping: named, by: \.itemId).mapValues(\.count)
                    for i in named.indices where (itemCounts[named[i].itemId] ?? 0) > 1 { named[i].used = nil }
                    // The password logins saved for the rp, listed under the passkey section (no secret is read).
                    let logins: [AFItem] = !wantPasswords || named.isEmpty ? [] : rows.filter {
                        $0.type == "login" && AutoFillModel.matches($0.urls, host: host)
                    }.map { AFItem(id: $0.id, title: $0.title, user: $0.userName, password: "", urls: $0.urls, vaultId: $0.vault) }
                        .sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
                    return (named, Array(logins.prefix(10)))
                }.value
                guard !ended else { return }   // cancelled while the vaults were read
                candidates = out; passwords = logins
                if out.isEmpty {
                    if credentialID != nil || want != nil {
                        // The QuickType identity names a passkey that is gone: rewrite the identities from the vault just
                        // read, then the system's own error (as the password path drops a gone record). The sheet waits 3 seconds
                        // for it at most; it goes on by itself and locks the session when it is done.
                        live = nil
                        let after = AfterFill()
                        let work = Task.detached(priority: .userInitiated) { await PasskeyIdentities.sync(session: s); s.lock() }
                        after.run { await work.value }
                        await AutoFillModel.settled(work, atMost: 3)
                        fail(.credentialIdentityNotFound)
                        return
                    }
                    if passwordFallback != nil { usePassword(); return }
                    phase = .error(String(localized: "No passkey saved for \(rp) in Pass.")); return
                }
                if credentialID != nil || want != nil, let only = out.first { await sign(only); return }
                // One Face ID in total: the unlock was the confirmation, a single passkey and no password row to offer signs at once.
                if out.count == 1, logins.isEmpty, let only = out.first { await sign(only); return }
                phase = .pick
            }
        } catch {
            phase = .error(!isRegister && AppModelMessage.isPlanEnded(error) ? AppModelMessage.nothingHere : AppModelMessage.text(error))
        }
    }

    /// The passkeys that may sign for `rp`: those of EVERY item (any type: login, passkey from CXF/Proton, other) whose
    /// record has exactly that rp id, the rp allowed by the crate's rule. A QuickType pick (`record`
    /// "<vaultId>/<itemId>/<passkeyId>", or only `credentialID`) narrows it to that one passkey.
    nonisolated static func candidates(_ rows: [Row], rp: String, allowed: [Data], credentialID: Data?, record: String?) -> [PasskeyCandidate] {
        guard rpAllowed(rp) else { return [] }
        let parts = record?.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        let wanted = parts.flatMap { $0.count == 3 ? (vault: $0[0], item: $0[1], passkey: $0[2]) : nil }
        var out: [(made: Int64, passkey: PasskeyCandidate)] = []
        for r in rows {
            if let wanted, wanted.vault != r.vault || wanted.item != r.id { continue }
            for p in r.passkeys where (p["rp_id"] as? String) == rp {
                guard let cid = p["credential_id"] as? String, let data = Data(b64u: cid) else { continue }
                if let wanted, (p["id"] as? String) != wanted.passkey { continue }
                if !allowed.isEmpty && !allowed.contains(data) { continue }
                if let want = credentialID, want != data { continue }
                guard let json = json(p) else { continue }
                out.append(((p["created"] as? NSNumber)?.int64Value ?? 0,
                            PasskeyCandidate(id: cid, title: r.title, user: (p["user_name"] as? String) ?? "", record: json,
                                             vault: r.vault, itemId: r.id)))
            }
        }
        // Newest first: a try the site or iOS refused leaves its passkey in the vault, and the one that works came after it.
        return out.sorted { $0.made > $1.made }.map(\.passkey)
    }

    /// A stored passkey (any item, any rp) whose credential id is in the request's exclude list.
    nonisolated static func holdsExcluded(_ rows: [Row], excluded: Set<Data>) -> Bool {
        guard !excluded.isEmpty else { return false }
        return rows.contains { r in
            r.passkeys.contains { p in (p["credential_id"] as? String).flatMap { Data(b64u: $0) }.map(excluded.contains) ?? false }
        }
    }

    /// Where a new passkey goes by default, among the items in vaults the account OWNS (F4, the Model.swift rule: a
    /// passkey saved by the extension never lands in another person's vault unless picked by hand): an item of any type
    /// that already holds a passkey for this rp and user name; else an item of any type saved for the rp (its websites)
    /// with that user name; else a login saved for the rp, as long as it has no other user name. nil: a new login.
    nonisolated static func registerTarget(_ rows: [Row], rp: String, user: String) -> Row? {
        pickTarget(rows.filter(\.owned), rp: rp, user: user)
    }

    /// The same rule over the vaults shared with this account that it may write to (editor, manager): offered as a
    /// second row the user must tap, never the default.
    nonisolated static func sharedRegisterTarget(_ rows: [Row], rp: String, user: String) -> Row? {
        pickTarget(rows.filter { !$0.owned && $0.vaultRole != "viewer" }, rp: rp, user: user)
    }

    nonisolated private static func pickTarget(_ rows: [Row], rp: String, user: String) -> Row? {
        func same(_ a: String, _ b: String) -> Bool { a.caseInsensitiveCompare(b) == .orderedSame }
        if let r = rows.first(where: { r in
            r.passkeys.contains { ($0["rp_id"] as? String) == rp && same(($0["user_name"] as? String) ?? "", user) }
        }) { return r }
        let forRp = rows.filter { AutoFillModel.matches($0.urls, host: rp) }
        if !user.isEmpty, let r = forRp.first(where: { same($0.userName, user) }) { return r }
        return forRp.first { $0.type == "login" && ($0.userName.isEmpty || same($0.userName, user)) }
    }

    /// One raw vault row: the item JSON stays a dictionary so saving it back keeps every key the app model drops.
    struct Row { let vault: String; let id: String; let revision: UInt64; var item: [String: Any]
        /// The account's role in the row's vault (listVaults; offline vaults list as owner) and the vault's name.
        var vaultRole: String = "owner"
        var vaultName: String = ""
        var owned: Bool { vaultRole == "owner" }
        var type: String { item["type"] == nil ? "" : PassItem.appType(raw: item) }
        var title: String { item["title"] as? String ?? "" }
        var urls: [String] { item["urls"] as? [String] ?? [] }
        var passkeys: [[String: Any]] { item["passkeys"] as? [[String: Any]] ?? [] }
        /// The item's user name field (the CredentialFields rule), "" when it has none.
        var userName: String {
            let fields = item["fields"] as? [[String: Any]] ?? []
            guard let i = CredentialFields.userIndex(names: fields.map { $0["name"] as? String ?? "" },
                                                     kinds: fields.map { $0["kind"] as? String ?? "" }) else { return "" }
            return fields[i]["value"] as? String ?? ""
        }
    }

    /// Every live item of every vault. An account reads the sealed copy and only what changed since
    /// (`ItemCache.hold`, `itemsNow`); an offline vault reads its pull. With no network: of the sealed copies
    /// (their revision is not known, 0).
    nonisolated static func rows(_ s: PassSession) throws -> [Row] {
        var out: [Row] = []
        var offline: Error?, read = 0
        let local = s.isLocal()
        for v in try Decode.vaults(try s.listVaults()) {
            let raw: String
            do {
                if local {
                    raw = try s.pullItems(vaultId: v.id, since: 0)
                } else {
                    ItemCache.hold(session: s, vaultId: v.id)
                    raw = try s.itemsNow(vaultId: v.id)
                }
            } catch where ItemCache.keepsCopy(error) {
                guard let copy = ItemCache.rawItems(session: s, vaultId: v.id) else { offline = error; continue }
                read += 1
                for c in copy {
                    guard let it = try JSONSerialization.jsonObject(with: Data(c.json.utf8)) as? [String: Any], it["trashed"] == nil else { continue }
                    out.append(Row(vault: v.id, id: c.id, revision: 0, item: it, vaultRole: v.role ?? "viewer", vaultName: v.name))
                }
                continue
            } catch where ItemCache.isGone(error) { continue }
            read += 1
            guard let o = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any],
                  let items = o["items"] as? [[String: Any]] else { continue }
            for e in items where (e["deleted"] as? Bool) != true {
                guard let it = e["item"] as? [String: Any], it["trashed"] == nil, let id = e["id"] as? String else { continue }
                out.append(Row(vault: v.id, id: id, revision: (e["revision"] as? NSNumber)?.uint64Value ?? 0, item: it,
                               vaultRole: v.role ?? "viewer", vaultName: v.name))
            }
        }
        if let offline, read == 0 { throw offline }
        return out
    }

    nonisolated static func json(_ o: Any) -> String? {
        guard JSONSerialization.isValidJSONObject(o), let d = try? JSONSerialization.data(withJSONObject: o) else { return nil }
        return String(data: d, encoding: .utf8)
    }

    // MARK: register

    /// ES256 (-7) is the only key Pass makes: a request that lists algorithms without it is refused before the unlock.
    /// An empty list is WebAuthn's default (ES256 and RS256), so it is accepted, as the crate's `create` does.
    nonisolated static func supportsES256(_ req: ASPasskeyCredentialRequest) -> Bool {
        req.supportedAlgorithms.isEmpty || req.supportedAlgorithms.contains(.ES256)
    }

    func createPasskey() async {
        guard case .register(let req) = op, let s = live else { return }
        // The site's user verification preference: Pass verifies (Face ID or the passcode) before every unlock, so UV is
        // set; a "required" request without that verification is never answered.
        if req.userVerificationPreference == .required && !userVerified { fail(.failed); return }
        phase = .loading
        let verified = userVerified, local = isLocal
        let into: String? = switch self.into { case .owned: ownedRef; case .shared: sharedRef; case .new: nil }
        let result: Result<ASPasskeyRegistrationCredential, Error> = await Task.detached(priority: .userInitiated) {
            do {
                guard let id = req.credentialIdentity as? ASPasskeyCredentialIdentity else { throw PassFfiError.Failed(message: "passkey_malformed") }
                let algs = req.supportedAlgorithms.map { $0.rawValue }
                let request: [String: Any] = [
                    "challenge": req.clientDataHash.b64u,
                    "rp": ["id": id.relyingPartyIdentifier, "name": id.relyingPartyIdentifier],
                    "user": ["id": id.userHandle.b64u, "name": id.userName],
                    "pubKeyCredParams": (algs.isEmpty ? [-7] : algs).map { ["type": "public-key", "alg": $0] },
                ]
                let now = Int64(Date().timeIntervalSince1970 * 1000)
                let out = try passkeyCreate(requestJson: Self.json(request) ?? "{}", origin: "https://" + id.relyingPartyIdentifier,
                                            nowMs: now, userVerified: verified, backedUp: true)
                guard let o = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any],
                      let record = o["record"] as? [String: Any], let cred = o["credential"] as? [String: Any],
                      let resp = cred["response"] as? [String: Any],
                      let rawId = (cred["rawId"] as? String).flatMap({ Data(b64u: $0) }),
                      let att = (resp["attestationObject"] as? String).flatMap({ Data(b64u: $0) }),
                      let authData = (resp["authenticatorData"] as? String).flatMap({ Data(b64u: $0) }) else {
                    throw PassFfiError.Failed(message: "passkey_malformed")
                }
                try Self.saveRecord(record, rp: id.relyingPartyIdentifier, user: id.userName, session: s, now: now, into: into)
                let c = ASPasskeyRegistrationCredential(relyingParty: id.relyingPartyIdentifier, clientDataHash: req.clientDataHash,
                                                        credentialID: rawId, attestationObject: att)
                #if DEBUG
                Self.record("created rp=\(id.relyingPartyIdentifier) \(Self.flagText(authData)) local=\(local)")
                #endif
                return .success(c)
            } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let c):
            guard !ended else { return }   // cancelled while it was made
            ended = true
            stage = "created"
            let s = live
            live = nil
            dropUnlocked()
            let after = AfterFill()
            completeRegistration(c)
            after.run { if let s { await PasskeyIdentities.sync(session: s); s.lock() } }   // po-i16: QuickType offers the new passkey
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
    }

    /// Into the item the sheet chose (`into`, "<vaultId>/<itemId>": the owned target by default, a shared one only when
    /// tapped), or a new login in the first vault the account owns (never a shared one). A chosen item that is gone by
    /// now becomes a new login in the owned vault, never a guess at another item. Throws unless the vault holds the passkey:
    /// only then may the site register it.
    nonisolated private static func saveRecord(_ record: [String: Any], rp: String, user: String, session s: PassSession, now: Int64, into: String?) throws {
        let saved: String
        do { saved = try writeRecord(record, rp: rp, user: user, session: s, now: now, into: into) }
        catch PassFfiError.Conflict {   // another device changed the login's passkeys in between: once more on what is there now
            saved = try writeRecord(record, rp: rp, user: user, session: s, now: now, into: into)
        }
        let list = (try JSONSerialization.jsonObject(with: Data(saved.utf8)) as? [String: Any])?["passkeys"] as? [[String: Any]] ?? []
        guard let id = record["credential_id"] as? String, list.contains(where: { $0["credential_id"] as? String == id }) else {
            throw PassFfiError.Failed(message: String(localized: "The passkey could not be saved. Try again."))
        }
    }

    /// The item as the vault has it after the write.
    nonisolated private static func writeRecord(_ record: [String: Any], rp: String, user: String, session s: PassSession, now: Int64, into: String?) throws -> String {
        // Only the chosen login is read (`into` is "<vault>/<item>"). Gone or in Trash: a new login, as before.
        if let into, let slash = into.firstIndex(of: "/") {
            let vault = String(into[..<slash]), id = String(into[into.index(after: slash)...])
            if let c = try EditorStore.storedCopy(session: s, vaultId: vault, itemId: id), !(c.raw["trashed"] is NSNumber) {
                var r = Row(vault: vault, id: id, revision: c.revision, item: c.raw)
                guard let base = json(r.item) else { throw PassFfiError.Failed(message: "passkey_malformed") }
                var list = r.passkeys; list.append(record)
                // Always newer than the form it replaces, also when the other device's clock is ahead.
                r.item["passkeys"] = list; r.item["updated"] = max(now, ((r.item["updated"] as? NSNumber)?.int64Value ?? 0) + 1)
                guard let j = json(r.item) else { throw PassFfiError.Failed(message: "passkey_malformed") }
                return try AFWrite(vault: vault, id: id, title: r.title, json: j, base: base, revision: c.revision).save(s)
            }
        }
        guard let vault = try Decode.ownedVault(try s.listVaults()) else {
            throw PassFfiError.Failed(message: String(localized: "No vault of your own to save the passkey in."))
        }
        let item: [String: Any] = [
            "v": 2, "type": "login", "title": rp,
            "fields": [["id": newId(), "name": "username", "kind": "text", "value": user]],
            "sections": [], "urls": [rp], "notes": "", "tags": [], "favorite": false, "pinned": false,
            "passkeys": [record], "attachments": [], "created": now, "updated": now,
        ]
        guard let j = json(item) else { throw PassFfiError.Failed(message: "passkey_malformed") }
        return try AFWrite(vault: vault.id, id: newId(), title: rp, json: j).save(s)
    }

    // MARK: assert

    /// `reply`: the pull behind a pick that was read alone; it goes into the copy after the sign-in.
    func sign(_ c: PasskeyCandidate, reply: (OneItem.Reply, ItemCache.Sealed)? = nil) async {
        guard case .assert(let rp, let hash, _, _) = op else { return }
        phase = .loading
        let verified = userVerified, local = isLocal
        let result: Result<ASPasskeyAssertionCredential, Error> = await Task.detached(priority: .userInitiated) {
            do {
                let request: [String: Any] = ["challenge": hash.b64u, "rpId": rp]
                let out = try passkeyGet(recordJson: c.record, requestJson: Self.json(request) ?? "{}",
                                         origin: "https://" + rp, userVerified: verified, backedUp: true)
                guard let o = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any],
                      let resp = o["response"] as? [String: Any],
                      let authData = (resp["authenticatorData"] as? String).flatMap({ Data(b64u: $0) }),
                      let rec = try JSONSerialization.jsonObject(with: Data(c.record.utf8)) as? [String: Any],
                      let handle = (rec["user_handle"] as? String).flatMap({ Data(b64u: $0) }),
                      let cid = Data(b64u: c.id) else { throw PassFfiError.Failed(message: "passkey_malformed") }
                // The system built the clientDataJSON: the signature covers its hash, not the one `passkeyGet` derived.
                let sig = try passkeySignAssertion(recordJson: c.record, authenticatorData: authData, clientDataHash: hash)
                #if DEBUG
                Self.record("signed rp=\(rp) \(Self.flagText(authData)) local=\(local)")
                #endif
                return .success(ASPasskeyAssertionCredential(userHandle: handle, relyingParty: rp, signature: sig,
                                                             clientDataHash: hash, authenticatorData: authData, credentialID: cid))
            } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let a):
            guard !ended else { return }   // cancelled while it was signed
            ended = true
            stage = "signed"
            // The sign-in first; the last use, the copy and the lock after it.
            let s = live, host = Site.host(of: rp) ?? rp
            live = nil
            dropUnlocked()
            let after = AfterFill()
            completeAssertion(a)
            after.run {
                guard let s else { return }
                Self.recordUse(c, host: host, session: s)
                if let (pull, copy) = reply, case .success(let json)? = pull.value(within: 30) {
                    ItemCache.apply(session: s, vaultId: copy.vault, from: copy.revision, reply: json)
                }
                PassKnown.askIfEnded(s)
                s.lock()
            }
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
    }

    /// Records the use for that login and the relying party's host (PI-18 Last used). A failed write never blocks the sign-in.
    nonisolated private static func recordUse(_ c: PasskeyCandidate, host: String, session: PassSession) {
        guard !c.vault.isEmpty, !c.itemId.isEmpty else { return }
        var usage = LoginUsage(vaultId: c.vault)
        usage.record(itemId: c.itemId, page: SitePage(host: host, path: ""))
        usage.save(session: session, vaultId: c.vault)
    }

    // MARK: DEBUG evidence

    nonisolated static func flagText(_ authData: Data) -> String {
        guard authData.count > 32 else { return "flags=?" }
        let f = authData[32]
        return "flags=0x\(String(f, radix: 16)) UP\(f & 1) UV\((f >> 2) & 1) BE\((f >> 3) & 1) BS\((f >> 4) & 1)"
    }
    #if DEBUG
    /// Appends a line to the shared group's passkey-stages.log (read by the evidence script).
    nonisolated static func record(_ line: String) {
        guard let dir = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: GroupStorage.groupId) else { return }
        let url = dir.appendingPathComponent("passkey-stages.log")
        let data = Data((line + "\n").utf8)
        if let h = try? FileHandle(forWritingTo: url) { h.seekToEndOfFile(); h.write(data); try? h.close() }
        else { try? data.write(to: url) }
    }
    #endif
}

// MARK: views (PI-09i, nearest PI-09 for registration, PI-O10 save)

struct PasskeySheet: View {
    @EnvironmentObject var m: PasskeyModel
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var size
    @State private var chosen = ""

    var body: some View {
        NavigationStack {
            content
                .navigationTitle("Pass")
                .navigationSubtitle(m.rp)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { m.cancel() }.accessibilityIdentifier("pk-cancel")
                    }
                }
        }
    }

    @ViewBuilder private var content: some View {
        switch m.phase {
        case .locked, .loading: locked
        case .handOver: handOver
        case .confirmRegister: confirm
        case .pick: pick
        case .error(let msg): errorView(msg)
        }
    }

    private var title: String { m.isRegister ? String(localized: "Save a passkey") : String(localized: "Sign in with a passkey") }
    private var subtitle: String {
        m.isRegister && !m.registerUser.isEmpty ? String(localized: "\(m.rp) \u{00B7} \(m.registerUser)") : m.rp
    }

    private func titleBlock(_ id: String) -> some View {
        HStack(spacing: 12) {
            // PI-09i: the Pass logo tile.
            Image("PassLogo").resizable().interpolation(.high).frame(width: 44, height: 44)
                .clipShape(RoundedRectangle(cornerRadius: 44 * 0.2)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.headline).accessibilityAddTraits(.isHeader).accessibilityIdentifier(id)
                Text(subtitle).font(.subheadline).foregroundStyle(t.textSecondary)
            }
            Spacer()
        }
        .padding(.horizontal, 20).padding(.top, 8)
    }

    // PI-09 shape / PI-O10: the locked sheet, in the words of a passkey.
    private var locked: some View {
        lockedBody
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    PrimaryButton(title: String(localized: "Unlock with \(Biometry.word)"), systemImage: Biometry.symbol, busy: m.phase == .loading, id: "pk-face-id") {
                        Task { await m.unlockWithFaceId() }
                    }
                }
                .padding(.horizontal, 20).padding(.bottom, 8)
            }
    }

    @ViewBuilder private var lockedBody: some View {
        if m.isRegister {
            // PI-O10: the title block, then one line.
            VStack(alignment: .leading, spacing: 16) {
                titleBlock("pk-register-title")
                Text("Unlock Pass to choose where this passkey goes.").font(.body).foregroundStyle(t.textSecondary)
                    .lineLimit(size.isAccessibilitySize ? nil : 1).minimumScaleFactor(size.isAccessibilitySize ? 1 : 0.8)
                    .padding(.horizontal, 20).accessibilityIdentifier("pk-locked")
                Spacer()
            }
        } else {
            AFMessage(symbol: "lock", title: String(localized: "Pass is locked"),
                      text: String(localized: "Unlock to sign in to \(m.rp) with a passkey."), titleId: "pk-locked")
        }
    }

    /// The extension never asks for the password (Argon2id, 256 MiB): the app unlocks the vault.
    private var handOver: some View {
        AFMessage(symbol: "lock", title: m.noSecret ? String(localized: "Turn on \(Biometry.word) in Pass") : String(localized: "Open Pass to unlock"),
                  text: m.noSecret
                    ? String(localized: "Turn on \(Biometry.word) or passcode unlock in Pass to use AutoFill: open Pass, go to Settings, and switch on Unlock with \(Biometry.word).")
                    : String(localized: "Open Pass and unlock it once. Then \(Biometry.word) works here."),
                  titleId: "pk-hand-over", textId: "pk-hand-over-text")
        .safeAreaInset(edge: .bottom) { AFHandOverButtons(cancel: { m.cancel() }, prefix: "pk") }
        #if DEBUG
        .overlay(alignment: .bottom) { Text(verbatim: "why: " + KeyStore.whyBox.text).font(.caption2).accessibilityIdentifier("pk-why") }
        #endif
    }

    // Registration after unlock (PI-O10b): the target login as the one row.
    private var confirm: some View {
        VStack(alignment: .leading, spacing: 0) {
            titleBlock("pk-register-title")
            List {
                Section {
                    if m.matched {
                        Button { m.into = .owned } label: {
                            rowLabel(title: m.target, sub: m.registerUser, trailing: m.into == .owned ? "checkmark" : "", letter: true)
                        }.buttonStyle(.plain).accessibilityIdentifier("pk-target")
                            .accessibilityAddTraits(m.into == .owned ? .isSelected : [])
                    }
                    if let shared = m.sharedTarget {
                        // F4: a login in a vault someone else shared; their vault would hold the private key.
                        Button { m.into = .shared } label: {
                            rowLabel(title: shared.title, sub: String(localized: "In \(shared.vault), shared with you"),
                                     trailing: m.into == .shared ? "checkmark" : "", letter: true)
                        }.buttonStyle(.plain).accessibilityIdentifier("pk-target-shared")
                            .accessibilityAddTraits(m.into == .shared ? .isSelected : [])
                    }
                    Button { m.into = .new } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "plus").font(.body).frame(width: 34).accessibilityHidden(true)
                            Text("A new login").font(.body)
                            Spacer()
                            if m.saveAsNew { Image(systemName: "checkmark").font(.footnote.weight(.semibold)).accessibilityHidden(true) }
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityIdentifier("pk-new-login")
                        .accessibilityAddTraits(m.saveAsNew ? .isSelected : [])
                } header: { AFHeader("Save into") }
                Section {
                    PrimaryButton(title: String(localized: "Save passkey"), id: "pk-create") { Task { await m.createPasskey() } }
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                } footer: {
                    if m.isLocal { Text("The passkey stays in your vault on this \(BBDevice.word). It syncs only if you turn on sync. Keep a backup of this vault: until then this passkey is only here.") }
                }
            }
            .listStyle(.insetGrouped)
        }
    }

    // PI-09i: the passkeys for the site first, under "Passkey"; "Use passkey" is the primary action.
    private var pick: some View {
        VStack(alignment: .leading, spacing: 0) {
            titleBlock("pk-sign-title")
            List {
                Section {
                    ForEach(Array(m.candidates.enumerated()), id: \.element.id) { n, c in
                        Button { chosen = c.id } label: { passkeyRow(c, selected: c.id == (chosen.isEmpty ? m.candidates.first?.id : chosen)) }
                            .buttonStyle(.plain).accessibilityIdentifier("pk-row-\(c.title)")
                            .accessibilityAddTraits(c.id == (chosen.isEmpty ? m.candidates.first?.id : chosen) ? .isSelected : [])
                            .listRowBackground(t.card)
                            .accessibilityElement(children: .contain).accessibilityIdentifier("af-passkey-row-\(n)")
                    }
                } header: { AFHeader("Passkey").accessibilityIdentifier("af-passkey-section") }
                Section {
                    VStack(spacing: 8) {
                        VStack(spacing: 0) {
                            PrimaryButton(title: String(localized: "Use passkey"), systemImage: "person.badge.key", id: "pk-continue") {
                                if let c = m.candidates.first(where: { $0.id == chosen }) ?? m.candidates.first { Task { await m.sign(c) } }
                            }
                        }
                        .accessibilityElement(children: .contain).accessibilityIdentifier("af-use-passkey")
                        if m.offersPasswords {
                            // PI-09i: the site also takes a password; the list opens on the same unlock.
                            Button("Use a password instead") { m.usePassword() }
                                .font(.headline).foregroundStyle(.primary).padding(.vertical, 8)
                                .frame(maxWidth: .infinity).contentShape(Rectangle())
                                .buttonStyle(.plain).accessibilityIdentifier("pk-use-password")
                        }
                    }
                    .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                } footer: {
                    Text("The passkey signs in on this \(BBDevice.word). Its private key never leaves your encrypted vault.")
                }
                if !m.passwords.isEmpty {
                    Section {
                        ForEach(m.passwords) { r in
                            Button { m.usePassword(record: "\(r.vaultId)/\(r.id)") } label: { AFLoginRow(item: r) }
                                .buttonStyle(.plain).accessibilityIdentifier("af-row-\(r.title)")
                                .listRowBackground(t.card)
                        }
                    } header: { AFHeader("Passwords") }
                }
            }
            .listStyle(.insetGrouped)
        }
    }

    /// Title, user name, relying party and "Used …", like Best match.
    private func passkeyRow(_ c: PasskeyCandidate, selected: Bool) -> some View {
        HStack(spacing: 12) {
            AFTile(side: 34) { Image(systemName: "person.badge.key").font(.subheadline) }
            VStack(alignment: .leading, spacing: 2) {
                Text(c.title).font(.body.weight(.medium)).lineLimit(1)
                Text(c.user).font(.footnote.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1)
                Text([c.rp, c.used].compactMap { $0 }.joined(separator: " \u{00B7} ")).font(.caption).foregroundStyle(t.textSecondary).lineLimit(1)
                    .accessibilityIdentifier("pk-match-\(c.title)")
            }
            Spacer()
            if m.candidates.count > 1 {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle").foregroundStyle(selected ? Color.primary : t.textQuaternary).accessibilityHidden(true)
            }
        }
        .contentShape(Rectangle())
    }

    private func rowLabel(title: String, sub: String, trailing: String = "chevron.right", letter: Bool = false) -> some View {
        HStack(spacing: 12) {
            AFTile(side: 34) {
                if letter { Text(String(title.prefix(1)).uppercased()).font(.subheadline.weight(.semibold)) }
                else { Image(systemName: "person.badge.key").font(.subheadline) }
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium)).lineLimit(1)
                Text(sub).font(.footnote.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer()
            if !trailing.isEmpty {
                Image(systemName: trailing).font(.footnote.weight(.semibold))
                    .foregroundStyle(trailing == "chevron.right" ? t.textQuaternary : .primary).accessibilityHidden(true)
            }
        }
        .contentShape(Rectangle())
    }

    // PI-09f shape
    private func errorView(_ msg: String) -> some View {
        AFMessage(symbol: "exclamationmark.circle", title: String(localized: "Pass can't use a passkey right now"), text: msg, textId: "pk-error", danger: true)
            .safeAreaInset(edge: .bottom) {
                GlassButton(title: String(localized: "Cancel"), id: "pk-error-cancel") { m.cancel() }
                    .padding(.horizontal, 20).padding(.bottom, 8)
            }
    }
}
