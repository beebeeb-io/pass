import AuthenticationServices
import SwiftUI
import UIKit

/// Passkey provider (deployment target 26.0): register a passkey into the vault and sign in with
/// one (PI-09i). Unlocks like the password AutoFill (Face ID or the password), builds the WebAuthn request from the
/// system's `clientDataHash`, and lets the crates (`passkey_create`, `passkey_get`, `passkey_sign_assertion`) do
/// all crypto. `backed_up` (the BS flag) is `!isLocal`: the offline vault is BE=1 BS=0, an account vault BE=1 BS=1.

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
    var vault = ""          // the login's vault and id: where the use is recorded after a sign-in (PI-18 Last used)
    var itemId = ""
}

@MainActor
final class PasskeyModel: ObservableObject {
    enum Phase: Equatable { case locked, password, loading, confirmRegister, pick, error(String) }
    @Published var phase: Phase = .locked
    @Published var wrongPassword = false
    @Published var faceIdFailed = false
    @Published var candidates: [PasskeyCandidate] = []
    @Published var target = ""          // where a new passkey will be saved (a login title, or "New login")
    /// A login for this site exists (the target row is shown); false when only "A new login" is possible.
    @Published var matched = true
    /// "A new login" is the chosen target (PI-O10b).
    @Published var saveAsNew = false
    /// The linked copy is gone: the "open Pass" message, nothing to retry here.
    @Published var linkedGone = false
    /// DEBUG stage (read by UI tests and the evidence script): "unlocked", "created flags=BE1BS0", "signed ...".
    @Published var stage = ""

    let op: PasskeyOp
    let isLocal: Bool
    let done: (Result<Void, Error>) -> Void
    let completeRegistration: (ASPasskeyRegistrationCredential) -> Void
    let completeAssertion: (ASPasskeyAssertionCredential) -> Void
    private let store = KeyStore()
    private let fetch: URLSessionFetch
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
        fetch = URLSessionFetch(base: base)
        account = PassSession.signedOut(fetch: fetch)
        isLocal = localExists(storage: GroupStorage.shared)
    }

    var rp: String { op.rp }
    /// Signed in to Pass through Drive (linked mode): the linked copy opens with the Face ID / passcode secret, no password.
    var isLinked: Bool { !isLocal && store.signInKind == .drive }
    var hasFaceId: Bool { isLocal ? true : (isLinked || store.faceIdEnabled) }
    var isRegister: Bool { if case .register = op { return true } else { return false } }
    var backedUp: Bool { !isLocal }
    /// The account name the new passkey is for (PI-O10 / O10b subtitle).
    var registerUser: String {
        if case .register(let r) = op, let id = r.credentialIdentity as? ASPasskeyCredentialIdentity { return id.userName }
        return ""
    }

    func cancel() {
        live?.lock(); live = nil
        done(.failure(NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.userCanceled.rawValue)))
    }

    // MARK: unlock

    func start() async {
        if !isLocal && !isLinked && store.sealed == nil { phase = .error(String(localized: "Open Beebeeb Pass and sign in first.")); return }
        #if DEBUG
        // Simulator evidence: BB_PASSKEY_DEBUG_PASSWORD unlocks without a Face ID prompt (the sim has no enrolment).
        if let pw = ProcessInfo.processInfo.environment["BB_PASSKEY_DEBUG_PASSWORD"] ?? UserDefaults(suiteName: GroupStorage.groupId)?.string(forKey: "bb-passkey-debug-password") {
            await unlock(password: pw); return
        }
        #endif
        if hasFaceId { await unlockWithFaceId() } else { phase = .password }
    }

    /// Linked path for register and sign-in: one secret read (Face ID, the system offers the passcode), then `open`.
    private func unlockLinked() async {
        guard store.sealedLinked != nil, store.sealedSession != nil else { markLinkedGone(); return }
        phase = .locked; faceIdFailed = false; linkedGone = false
        switch await store.linkedSecret(reason: String(localized: "Unlock Beebeeb Pass to use a passkey")) {
        case .secret(let s): await open(secret: s, password: nil, linked: true)
        case .cancelled, .failed: faceIdFailed = true
        case .gone: markLinkedGone()
        }
    }

    private func markLinkedGone() {
        linkedGone = true
        phase = .error(String(localized: "Pass couldn't read the vault on this iPhone, so no passkey was used. Open Pass to check it, then try again."))
    }

    func unlockWithFaceId() async {
        if isLinked { await unlockLinked(); return }
        phase = .locked; faceIdFailed = false
        if isLocal {
            switch await store.localFaceIdSecretResult(reason: String(localized: "Unlock Beebeeb Pass to use a passkey")) {
            case .secret(let s): await open(secret: s, password: nil)
            case .cancelled, .failed: faceIdFailed = true
            case .unavailable: phase = .password
            }
        } else {
            guard store.sealedBio != nil, store.sealedSession != nil else { phase = .password; return }
            do { await open(secret: try await store.faceIdSecret(reason: String(localized: "Unlock Beebeeb Pass to use a passkey")), password: nil) }
            catch { faceIdFailed = true }
        }
    }

    func unlock(password: String) async {
        if isLinked { await unlockLinked(); return }
        await open(secret: nil, password: password)
    }

    private func open(secret: Data?, password: String?, linked: Bool = false) async {
        let wasPassword = phase == .password
        wrongPassword = false; phase = .loading
        let f = fetch, local = isLocal, acct = account, device = store.deviceId, ks = store
        let sealed = linked ? store.sealedLinked : (secret != nil ? store.sealedBio : store.sealed), sealedSession = store.sealedSession
        let result: Result<PassSession, Error> = await Task.detached(priority: .userInitiated) {
            do {
                if local {
                    if let secret {
                        return .success(try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f,
                                                                        credential: Self.localFaceCredential, secret: secret))
                    }
                    return .success(try PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: password ?? ""))
                }
                guard let sealed, let sealedSession else { throw PassFfiError.Failed(message: String(localized: "Open Beebeeb Pass and sign in first.")) }
                if let secret {
                    try ks.unlockWithSecret(acct, slot: linked ? .linked : .bio, sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: device)
                } else {
                    try acct.unlockPassword(sealed: sealed, password: password ?? "", sealedSession: sealedSession, deviceId: device)
                }
                return .success(acct)
            } catch { return .failure(error) }
        }.value
        switch result {
        case .failure(let e):
            if linked { markLinkedGone() }
            else if wasPassword && AppModelMessage.isWrongPassword(e) { wrongPassword = true; phase = .password }
            else if secret != nil { phase = .password }
            else { phase = .error(AppModelMessage.text(e)) }
        case .success(let s):
            live = s; userVerified = true; stage = "unlocked"
            await afterUnlock(s)
        }
    }

    // MARK: after unlock

    private func afterUnlock(_ s: PassSession) async {
        do {
            switch op {
            case .register(let req):
                let rows = try await Task.detached { try Self.rows(s) }.value
                let host = rp
                let match = rows.first { $0.type == "login" && AutoFillModel.matches($0.urls, host: host) }
                target = match?.title ?? String(localized: "New login for \(host)")
                matched = match != nil; saveAsNew = match == nil
                phase = .confirmRegister
                _ = req
            case .assert(let rp, _, let allowed, let credentialID):
                let rows = try await Task.detached { try Self.rows(s) }.value
                var out: [PasskeyCandidate] = []
                for r in rows {
                    for p in r.passkeys where (p["rp_id"] as? String) == rp {
                        guard let cid = p["credential_id"] as? String, let data = Data(b64u: cid) else { continue }
                        if !allowed.isEmpty && !allowed.contains(data) { continue }
                        if let want = credentialID, want != data { continue }
                        guard let json = Self.json(p) else { continue }
                        out.append(PasskeyCandidate(id: cid, title: r.title, user: (p["user_name"] as? String) ?? "", record: json,
                                                vault: r.vault, itemId: r.id))
                    }
                }
                candidates = out
                if out.isEmpty { phase = .error(String(localized: "No passkey saved for \(rp) in Pass.")); return }
                if credentialID != nil, let only = out.first { await sign(only); return }
                phase = .pick
            }
        } catch { phase = .error(AppModelMessage.text(error)) }
    }

    /// One raw vault row: the item JSON stays a dictionary so saving it back keeps every key the app model drops.
    struct Row { let vault: String; let id: String; let revision: UInt64; var item: [String: Any]
        var type: String { item["type"] as? String ?? "" }
        var title: String { item["title"] as? String ?? "" }
        var urls: [String] { item["urls"] as? [String] ?? [] }
        var passkeys: [[String: Any]] { item["passkeys"] as? [[String: Any]] ?? [] }
    }

    nonisolated static func rows(_ s: PassSession) throws -> [Row] {
        var out: [Row] = []
        for v in try Decode.vaults(try s.listVaults()) {
            let raw = try s.pullItems(vaultId: v.id, since: 0)
            guard let o = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any],
                  let items = o["items"] as? [[String: Any]] else { continue }
            for e in items where (e["deleted"] as? Bool) != true {
                guard let it = e["item"] as? [String: Any], it["trashed"] == nil, let id = e["id"] as? String else { continue }
                out.append(Row(vault: v.id, id: id, revision: (e["revision"] as? NSNumber)?.uint64Value ?? 0, item: it))
            }
        }
        return out
    }

    nonisolated static func json(_ o: Any) -> String? {
        guard JSONSerialization.isValidJSONObject(o), let d = try? JSONSerialization.data(withJSONObject: o) else { return nil }
        return String(data: d, encoding: .utf8)
    }

    // MARK: register

    func createPasskey() async {
        guard case .register(let req) = op, let s = live else { return }
        phase = .loading
        let verified = userVerified, backed = backedUp, forceNew = saveAsNew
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
                                            nowMs: now, userVerified: verified, backedUp: backed)
                guard let o = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any],
                      let record = o["record"] as? [String: Any], let cred = o["credential"] as? [String: Any],
                      let resp = cred["response"] as? [String: Any],
                      let rawId = (cred["rawId"] as? String).flatMap({ Data(b64u: $0) }),
                      let att = (resp["attestationObject"] as? String).flatMap({ Data(b64u: $0) }),
                      let authData = (resp["authenticatorData"] as? String).flatMap({ Data(b64u: $0) }) else {
                    throw PassFfiError.Failed(message: "passkey_malformed")
                }
                try Self.saveRecord(record, rp: id.relyingPartyIdentifier, user: id.userName, session: s, now: now, forceNew: forceNew)
                let c = ASPasskeyRegistrationCredential(relyingParty: id.relyingPartyIdentifier, clientDataHash: req.clientDataHash,
                                                        credentialID: rawId, attestationObject: att)
                #if DEBUG
                Self.record("created rp=\(id.relyingPartyIdentifier) \(Self.flagText(authData)) local=\(!backed)")
                #endif
                return .success(c)
            } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let c):
            stage = "created"
            if let s = live { await PasskeyIdentities.sync(session: s) }   // po-i16: QuickType offers the new passkey
            live?.lock(); live = nil
            completeRegistration(c)
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
    }

    /// Into an existing login for the rp, or a new login in the first vault the account owns (never a shared one).
    nonisolated private static func saveRecord(_ record: [String: Any], rp: String, user: String, session s: PassSession, now: Int64, forceNew: Bool) throws {
        let rows = try rows(s)
        if !forceNew, var r = rows.first(where: { $0.type == "login" && AutoFillModel.matches($0.urls, host: rp) }) {
            var list = r.passkeys; list.append(record)
            r.item["passkeys"] = list; r.item["updated"] = now
            guard let j = json(r.item) else { throw PassFfiError.Failed(message: "passkey_malformed") }
            _ = try s.saveItemMerged(vaultId: r.vault, itemId: r.id, itemJson: j)
            return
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
        _ = try s.saveItemMerged(vaultId: vault.id, itemId: newId(), itemJson: j)
    }

    // MARK: assert

    func sign(_ c: PasskeyCandidate) async {
        guard case .assert(let rp, let hash, _, _) = op else { return }
        phase = .loading
        let verified = userVerified, backed = backedUp
        let result: Result<ASPasskeyAssertionCredential, Error> = await Task.detached(priority: .userInitiated) {
            do {
                let request: [String: Any] = ["challenge": hash.b64u, "rpId": rp]
                let out = try passkeyGet(recordJson: c.record, requestJson: Self.json(request) ?? "{}",
                                         origin: "https://" + rp, userVerified: verified, backedUp: backed)
                guard let o = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any],
                      let resp = o["response"] as? [String: Any],
                      let authData = (resp["authenticatorData"] as? String).flatMap({ Data(b64u: $0) }),
                      let rec = try JSONSerialization.jsonObject(with: Data(c.record.utf8)) as? [String: Any],
                      let handle = (rec["user_handle"] as? String).flatMap({ Data(b64u: $0) }),
                      let cid = Data(b64u: c.id) else { throw PassFfiError.Failed(message: "passkey_malformed") }
                // The system built the clientDataJSON: the signature covers its hash, not the one `passkeyGet` derived.
                let sig = try passkeySignAssertion(recordJson: c.record, authenticatorData: authData, clientDataHash: hash)
                #if DEBUG
                Self.record("signed rp=\(rp) \(Self.flagText(authData)) local=\(!backed)")
                #endif
                return .success(ASPasskeyAssertionCredential(userHandle: handle, relyingParty: rp, signature: sig,
                                                             clientDataHash: hash, authenticatorData: authData, credentialID: cid))
            } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let a):
            stage = "signed"
            recordUse(c, session: live)
            live?.lock(); live = nil; completeAssertion(a)
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
    }

    /// Records the use for that login and the relying party's host (PI-18 Last used). A failed write never blocks the sign-in.
    private func recordUse(_ c: PasskeyCandidate, session: PassSession?) {
        guard let session, !c.vault.isEmpty, !c.itemId.isEmpty else { return }
        var usage = LoginUsage.load(session: session, vaultId: c.vault)
        usage.record(itemId: c.itemId, page: SitePage(host: Site.host(of: rp) ?? rp, path: ""))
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
    @State private var password = ""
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
        case .password: passwordEntry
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
            AFTile(side: 44, radius: Radius.xl) { Image(systemName: "person.badge.key").font(.title3) }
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
                    PrimaryButton(title: String(localized: "Unlock with Face ID"), systemImage: "faceid", busy: m.phase == .loading, id: "pk-face-id") {
                        Task { await m.unlockWithFaceId() }
                    }
                    if !m.isLinked {
                        Button("Use password") { m.phase = .password }.font(.headline).foregroundStyle(.primary)
                            .padding(.vertical, 8).accessibilityIdentifier("pk-use-password")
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

    private var passwordEntry: some View {
        ScrollView {
            VStack(spacing: 14) {
                Text("Enter your password").font(.title2.weight(.semibold)).padding(.top, 20).accessibilityAddTraits(.isHeader)
                BBField(label: String(localized: "Password"), icon: "lock", text: $password, secure: true, id: "pk-password",
                        onSubmit: { Task { await m.unlock(password: password) } }) { EmptyView() }
                if m.wrongPassword { ErrorLine(text: String(localized: "Wrong password. Try again.")) }
                PrimaryButton(title: String(localized: "Unlock"), id: "pk-unlock") { Task { await m.unlock(password: password) } }
            }
            .padding(.horizontal, 20)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    // Registration after unlock (PI-O10b): the target login as the one row.
    private var confirm: some View {
        VStack(alignment: .leading, spacing: 0) {
            titleBlock("pk-register-title")
            List {
                Section {
                    if m.matched {
                        Button { m.saveAsNew = false } label: {
                            rowLabel(title: m.target, sub: m.registerUser, trailing: m.saveAsNew ? "" : "checkmark", letter: true)
                        }.buttonStyle(.plain).accessibilityIdentifier("pk-target")
                            .accessibilityAddTraits(m.saveAsNew ? [] : .isSelected)
                    }
                    Button { m.saveAsNew = true } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "plus").font(.body).frame(width: 34).accessibilityHidden(true)
                            Text("A new login").font(.body)
                            Spacer()
                            if m.saveAsNew || !m.matched { Image(systemName: "checkmark").font(.footnote.weight(.semibold)).accessibilityHidden(true) }
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityIdentifier("pk-new-login")
                        .accessibilityAddTraits(m.saveAsNew || !m.matched ? .isSelected : [])
                } header: { AFHeader("Save into") }
                Section {
                    PrimaryButton(title: String(localized: "Save passkey"), id: "pk-create") { Task { await m.createPasskey() } }
                        .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                } footer: {
                    Text("The passkey stays in your vault on this iPhone. It syncs only if you turn on sync.")
                }
            }
            .listStyle(.insetGrouped)
        }
    }

    // PI-09i
    private var pick: some View {
        VStack(alignment: .leading, spacing: 0) {
            titleBlock("pk-sign-title")
            List {
                Section {
                    ForEach(m.candidates) { c in
                        Button { chosen = c.id } label: { rowLabel(title: c.title, sub: c.user) }
                            .buttonStyle(.plain).accessibilityIdentifier("pk-row-\(c.title)")
                            .accessibilityAddTraits(c.id == (chosen.isEmpty ? m.candidates.first?.id : chosen) ? .isSelected : [])
                    }
                }
                Section {
                    VStack(spacing: 8) {
                        PrimaryButton(title: String(localized: "Continue with Face ID"), systemImage: "faceid", id: "pk-continue") {
                            if let c = m.candidates.first(where: { $0.id == chosen }) ?? m.candidates.first { Task { await m.sign(c) } }
                        }
                        if !m.isLinked {
                            Button("Use a password instead") { m.phase = .password }.font(.headline).foregroundStyle(.primary)
                                .padding(.vertical, 8).accessibilityIdentifier("pk-use-password")
                        }
                    }
                    .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
                } footer: {
                    Text("The passkey signs in on this iPhone. Its private key never leaves your encrypted vault.")
                }
            }
            .listStyle(.insetGrouped)
        }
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
