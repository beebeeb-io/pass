import AuthenticationServices
import SwiftUI
import UIKit

/// Passkey provider (iOS 17+; the deployment target is 17.0): register a passkey into the vault and sign in with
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
}

@MainActor
final class PasskeyModel: ObservableObject {
    enum Phase: Equatable { case locked, password, loading, confirmRegister, pick, error(String) }
    @Published var phase: Phase = .locked
    @Published var wrongPassword = false
    @Published var faceIdFailed = false
    @Published var candidates: [PasskeyCandidate] = []
    @Published var target = ""          // where a new passkey will be saved (a login title, or "New login")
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
    var hasFaceId: Bool { isLocal ? true : store.faceIdEnabled }
    var isRegister: Bool { if case .register = op { return true } else { return false } }
    var backedUp: Bool { !isLocal }

    func cancel() {
        live?.lock(); live = nil
        done(.failure(NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.userCanceled.rawValue)))
    }

    // MARK: unlock

    func start() async {
        if !isLocal && store.sealed == nil { phase = .error("Open Beebeeb Pass and sign in first."); return }
        #if DEBUG
        // Simulator evidence: BB_PASSKEY_DEBUG_PASSWORD unlocks without a Face ID prompt (the sim has no enrolment).
        if let pw = ProcessInfo.processInfo.environment["BB_PASSKEY_DEBUG_PASSWORD"] ?? UserDefaults(suiteName: GroupStorage.groupId)?.string(forKey: "bb-passkey-debug-password") {
            await unlock(password: pw); return
        }
        #endif
        if hasFaceId { await unlockWithFaceId() } else { phase = .password }
    }

    func unlockWithFaceId() async {
        phase = .locked; faceIdFailed = false
        if isLocal {
            switch await store.localFaceIdSecretResult(reason: "Unlock Beebeeb Pass to use a passkey") {
            case .secret(let s): await open(secret: s, password: nil)
            case .cancelled, .failed: faceIdFailed = true
            case .unavailable: phase = .password
            }
        } else {
            guard store.sealedBio != nil, store.sealedSession != nil else { phase = .password; return }
            do { await open(secret: Data((try await store.faceIdSecret(reason: "Unlock Beebeeb Pass to use a passkey")).utf8), password: nil) }
            catch { faceIdFailed = true }
        }
    }

    func unlock(password: String) async { await open(secret: nil, password: password) }

    private func open(secret: Data?, password: String?) async {
        let wasPassword = phase == .password
        wrongPassword = false; phase = .loading
        let f = fetch, local = isLocal, acct = account, device = store.deviceId
        let sealed = secret != nil ? store.sealedBio : store.sealed, sealedSession = store.sealedSession
        let result: Result<PassSession, Error> = await Task.detached(priority: .userInitiated) {
            do {
                if local {
                    if let secret {
                        return .success(try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f,
                                                                        credential: Self.localFaceCredential, secret: secret))
                    }
                    return .success(try PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: password ?? ""))
                }
                guard let sealed, let sealedSession else { throw PassFfiError.Failed(message: "Open Beebeeb Pass and sign in first.") }
                let pw = secret.flatMap { String(data: $0, encoding: .utf8) } ?? password ?? ""
                try acct.unlockPassword(sealed: sealed, password: pw, sealedSession: sealedSession, deviceId: device)
                return .success(acct)
            } catch { return .failure(error) }
        }.value
        switch result {
        case .failure(let e):
            let m = AppModelMessage.text(e)
            if wasPassword && (m == "Wrong email or password." || m.contains("wrong_password")) { wrongPassword = true; phase = .password }
            else if secret != nil { phase = .password }
            else { phase = .error(m) }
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
                target = match?.title ?? "New login for \(host)"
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
                        out.append(PasskeyCandidate(id: cid, title: r.title, user: (p["user_name"] as? String) ?? "", record: json))
                    }
                }
                candidates = out
                if out.isEmpty { phase = .error("No passkey saved for \(rp) in Pass."); return }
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
        let verified = userVerified, backed = backedUp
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
                try Self.saveRecord(record, rp: id.relyingPartyIdentifier, user: id.userName, session: s, now: now)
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

    /// Into an existing login for the rp, or a new login in the first vault.
    nonisolated private static func saveRecord(_ record: [String: Any], rp: String, user: String, session s: PassSession, now: Int64) throws {
        let rows = try rows(s)
        if var r = rows.first(where: { $0.type == "login" && AutoFillModel.matches($0.urls, host: rp) }) {
            var list = r.passkeys; list.append(record)
            r.item["passkeys"] = list; r.item["updated"] = now
            guard let j = json(r.item) else { throw PassFfiError.Failed(message: "passkey_malformed") }
            _ = try s.saveItemMerged(vaultId: r.vault, itemId: r.id, itemJson: j)
            return
        }
        guard let vault = try Decode.vaults(try s.listVaults()).first else { throw PassFfiError.Failed(message: "No vault to save the passkey in.") }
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
        case .success(let a): stage = "signed"; live?.lock(); live = nil; completeAssertion(a)
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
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

// MARK: views (PI-09i, nearest PI-09 for registration)

struct PasskeySheet: View {
    @EnvironmentObject var m: PasskeyModel
    @Environment(\.theme) private var t
    @State private var password = ""

    var body: some View {
        VStack(spacing: 0) {
            header
            switch m.phase {
            case .locked, .loading: locked
            case .password: passwordEntry
            case .confirmRegister: confirm
            case .pick: pick
            case .error(let msg): errorView(msg)
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .background(t.surface.ignoresSafeArea())
    }

    private var header: some View {
        VStack(spacing: 6) {
            ZStack {
                HStack {
                    Button("Cancel") { m.cancel() }.font(.system(size: 17)).foregroundStyle(t.textSecondary)
                        .accessibilityIdentifier("pk-cancel")
                    Spacer()
                }
                HStack(spacing: 6) {
                    RoundedRectangle(cornerRadius: 5).fill(t.accent).frame(width: 20, height: 20)
                        .overlay(Text("b").font(.system(size: 13, weight: .heavy)).foregroundStyle(t.accentTextOn))
                    Text("Pass").font(.system(size: 17, weight: .semibold))
                }
            }
            Text(m.rp).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.textSecondary)
        }
        .padding(.horizontal, 16).padding(.top, 16).padding(.bottom, 12)
    }

    private var title: String { m.isRegister ? "Create a passkey" : "Sign in with a passkey" }

    private func tileIcon(_ name: String) -> some View {
        Image(systemName: name).font(.system(size: 20)).frame(width: 44, height: 44)
            .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
    }

    // PI-09 shape: the locked sheet, in the words of a passkey.
    private var locked: some View {
        VStack(spacing: 10) {
            Spacer().frame(height: 24)
            Image(systemName: "lock").font(.system(size: 26)).frame(width: 56, height: 56)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
            Text("Pass is locked").font(.system(size: 22, weight: .semibold)).padding(.top, 8)
                .accessibilityIdentifier("pk-locked")
            Text(m.isRegister ? "Unlock to save a new passkey for \(m.rp)." : "Unlock to sign in to \(m.rp) with a passkey.")
                .font(.system(size: 15)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center).padding(.horizontal, 28)
            Spacer()
            if m.hasFaceId {
                PrimaryButton(title: "Unlock with Face ID", busy: m.phase == .loading, id: "pk-face-id") {
                    Task { await m.unlockWithFaceId() }
                }
            }
            Button("Use password") { m.phase = .password }.font(.system(size: 17, weight: .semibold))
                .padding(.vertical, 12).accessibilityIdentifier("pk-use-password")
        }
        .padding(.horizontal, 20).padding(.bottom, 16)
    }

    private var passwordEntry: some View {
        VStack(spacing: 14) {
            Text("Enter your password").font(.system(size: 22, weight: .semibold)).padding(.top, 20)
            BBField(label: "Password", icon: "lock", text: $password, secure: true, id: "pk-password",
                    onSubmit: { Task { await m.unlock(password: password) } }) { EmptyView() }
            if m.wrongPassword { ErrorLine(text: "Wrong password. Try again.") }
            PrimaryButton(title: "Unlock", id: "pk-unlock") { Task { await m.unlock(password: password) } }
            Spacer()
        }
        .padding(.horizontal, 20)
    }

    // Not drawn: registration after unlock. Nearest PI-09i: same title block, the target login as the one row.
    private var confirm: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                tileIcon("person.badge.key")
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.system(size: 17, weight: .semibold)).accessibilityIdentifier("pk-register-title")
                    Text(m.rp).font(.system(size: 15)).foregroundStyle(t.textSecondary)
                }
            }
            row(title: m.target, sub: "Saved in this login's encrypted vault", id: "pk-target")
            PrimaryButton(title: "Create passkey", id: "pk-create") { Task { await m.createPasskey() } }
            Text(m.backedUp ? "This passkey syncs with your Beebeeb account. Its private key never leaves your encrypted vault."
                            : "This passkey stays on this iPhone. Its private key never leaves your encrypted vault.")
                .font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(.horizontal, 4)
            Spacer()
        }
        .padding(.horizontal, 16)
    }

    // PI-09i
    private var pick: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                tileIcon("person.badge.key")
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.system(size: 17, weight: .semibold)).accessibilityIdentifier("pk-sign-title")
                    Text(m.rp).font(.system(size: 15)).foregroundStyle(t.textSecondary)
                }
            }
            VStack(spacing: 0) {
                ForEach(Array(m.candidates.enumerated()), id: \.element.id) { i, c in
                    Button { Task { await m.sign(c) } } label: {
                        rowLabel(title: c.title, sub: c.user)
                    }.buttonStyle(.plain).accessibilityIdentifier("pk-row-\(c.title)")
                    if i < m.candidates.count - 1 { Divider().padding(.leading, 60) }
                }
            }
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            Text(m.backedUp ? "The passkey signs in through your Beebeeb account. Its private key never leaves your encrypted vault."
                            : "The passkey signs in on this iPhone. Its private key never leaves your encrypted vault.")
                .font(.system(size: 13)).foregroundStyle(t.textSecondary).padding(.horizontal, 4)
            Spacer()
        }
        .padding(.horizontal, 16)
    }

    private func row(title: String, sub: String, id: String) -> some View {
        rowLabel(title: title, sub: sub)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 0.5))
            .accessibilityIdentifier(id)
    }

    private func rowLabel(title: String, sub: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "person.badge.key").font(.system(size: 15)).frame(width: 34, height: 34)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.lg))
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 17, weight: .medium)).lineLimit(1)
                Text(sub).font(.system(size: 13, design: .monospaced)).foregroundStyle(t.textSecondary).lineLimit(1)
            }
            Spacer()
            Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(t.textQuaternary)
        }
        .padding(.horizontal, 14).padding(.vertical, 10).contentShape(Rectangle())
    }

    // PI-09f shape
    private func errorView(_ msg: String) -> some View {
        VStack(spacing: 10) {
            Spacer().frame(height: 24)
            Image(systemName: "exclamationmark.triangle").font(.system(size: 24)).frame(width: 52, height: 52)
                .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
            Text("Pass can't use a passkey right now").font(.system(size: 20, weight: .semibold)).multilineTextAlignment(.center)
            Text(msg).font(.system(size: 15)).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .accessibilityIdentifier("pk-error")
            Spacer()
            Button("Cancel") { m.cancel() }.font(.system(size: 17, weight: .semibold)).padding(.vertical, 12)
        }
        .padding(.horizontal, 24).padding(.bottom, 16)
    }
}
