import os
import CryptoKit
import AuthenticationServices
import Darwin
import LocalAuthentication
import Security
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
    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        Self.logIdentifiers("passwords", serviceIdentifiers)
        presentList(page: Self.page(serviceIdentifiers) ?? SitePage(host: "", path: ""), recordIdentifier: nil,
                    app: Self.app(serviceIdentifiers))
    }

    /// An app with no trusted website (iOS 26.2+): the first `.app` identifier, as an `AppPage` (its App ID exactly as given,
    /// its display name or ""). nil when a `.URL` or `.domain` identifier is present: the site route then runs unchanged.
    nonisolated static func app(_ ids: [ASCredentialServiceIdentifier]) -> AppPage? {
        guard #available(iOS 26.2, *) else { return nil }
        guard !ids.contains(where: { kind($0) != .untrusted }) else { return nil }
        guard let a = ids.first(where: { $0.type == .app && !$0.identifier.isEmpty }) else { return nil }
        return AppPage(id: a.identifier, name: a.displayName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "")
    }

    /// DEBUG only: one line per request with each identifier's type, identifier and display name (no user names, no
    /// passwords), for the sim leg's identifiers.txt.
    nonisolated static func logIdentifiers(_ request: String, _ ids: [ASCredentialServiceIdentifier]) {
        #if DEBUG
        let parts = ids.map { i -> String in
            let type: String
            switch i.type {
            case .URL: type = "URL"
            case .domain: type = "domain"
            default:
                if #available(iOS 26.2, *), i.type == .app { type = "app" } else { type = "raw\(i.type.rawValue)" }
            }
            var name = "nil"
            if #available(iOS 26.2, *), let n = i.displayName { name = "\"\(n)\"" }
            return "type=\(type) identifier=\(i.identifier) displayName=\(name)"
        }
        PasskeyIdentities.debugLog("autofill-request \(request) count=\(ids.count) " + parts.joined(separator: " | "))
        #endif
    }

    /// F1: the identifier's kind decides what it may be. `.URL` is an origin, `.domain` a domain (https, default port);
    /// any other kind (iOS 26.2's `.app`, an App ID no domain vouches for, or a kind added later) is untrusted.
    nonisolated static func kind(_ id: ASCredentialServiceIdentifier) -> SiteIdentifierKind {
        switch id.type {
        case .URL: return .url
        case .domain: return .domain
        default: return .untrusted
        }
    }

    /// The asking page: the first identifier of a trusted kind that parses. nil when there is none: the sheet then has no
    /// site (no Best match, no fill without a tap, nothing saved as a website), only the searchable list.
    nonisolated static func page(_ ids: [ASCredentialServiceIdentifier]) -> SitePage? {
        ids.lazy.compactMap { Site.page(of: $0.identifier, kind: kind($0)) }.first
    }

    /// F6: the sheet went away (swiped down, the host app ended the request, or a request completed): nothing unlocked
    /// stays behind. A finished pick or save already handed its session on, so this only locks what is still held.
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        model?.dropUnlocked()
        passkeyModel?.dropUnlocked()
        visible = false
    }

    /// The Face ID prompt must not start from prepare*(): the view is not in a window yet, so LAContext fails at once and
    /// the sheet sat on "Pass is locked" until a tap. The unlock starts when the sheet is on screen, once per presentation
    /// (the pending work is consumed), so a cancel is never followed by another prompt: the button is the retry.
    private var visible = false
    private var pendingStart: (() async -> Void)?

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        visible = true
        runPendingStart()
    }

    private func startWhenVisible(_ work: @escaping () async -> Void) {
        pendingStart = work
        if visible { runPendingStart() }
    }

    private func runPendingStart() {
        guard let work = pendingStart else { return }
        pendingStart = nil
        Task { await work() }
    }

    /// The AutoFill sheet (locked first, PI-09). With a record identifier it fills that login the moment the vault opens;
    /// when the login is gone it shows the suggestion list.
    /// `session`: a vault the passkey sheet already opened ("Use a password instead", PI-09i): the list reads it, no
    /// second Face ID.
    private func presentList(page: SitePage, recordIdentifier: String?, codes: Bool = false, save: AFSaveRequest? = nil,
                             saved: (() -> Void)? = nil, session: PassSession? = nil, cached: Bool = false, text: Bool = false,
                             app: AppPage? = nil) {
        let m = AutoFillModel(host: page.host, scheme: page.scheme, port: page.port,
                              pick: { [weak self] user, password in
                                  self?.extensionContext.completeRequest(
                                      withSelectedCredential: AutoFillModel.credential(user: user, password: password))
                              },
                              cancel: { [weak self] in
                                  self?.extensionContext.cancelRequest(
                                      withError: NSError(domain: ASExtensionErrorDomain,
                                                         code: ASExtensionError.userCanceled.rawValue))
                              })
        m.path = page.path
        Task.detached { await RankBoost.lowerIfExpired() }   // 105: a raise from an earlier fill that was never lowered
        // An App ID only for a page with no trusted website (`app(_:)` already says nil then; the host check is belt and braces).
        if page.host.isEmpty { m.app = app }
        m.wantedRecord = recordIdentifier
        if codes {
            m.mode = .codes
            m.pickCode = { [weak self] code in
                self?.extensionContext.completeOneTimeCodeRequest(using: ASOneTimeCodeCredential(code: code))
            }
        }
        if text {
            m.mode = .text
            m.pickText = { [weak self] value in
                // The sheet's own search field may still hold the keyboard: let go of it first, so iOS routes the text to the field
                // the user was typing in and not to this sheet.
                self?.view.endEditing(true)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
                    guard let self else { return }
                    AutoFillModel.textLog.notice("text insert: handing \(value.count) characters to iOS")
                    self.extensionContext.completeRequest(withTextToInsert: value) { expired in
                        AutoFillModel.textLog.notice("text insert: iOS completed, expired=\(expired)")
                    }
                }
            }
        }
        if let save {
            m.mode = .save
            m.saveRequest = save
            m.completeSave = saved
        }
        model = m
        embed(Themed { AutoFillSheet().environmentObject(m) })
        if let session { m.hidePasskeyRow = true; Task { await m.adopt(session, cached: cached) }; return }
        // Face ID first when it is set up; the sheet shows the locked frame while it runs (PI-09).
        startWhenVisible { await m.start() }
    }

    /// The sheet on screen; replaced when the passkey sheet hands over to the password list.
    private var hosted: UIViewController?

    private func embed<V: View>(_ root: V) {
        if let old = hosted {
            old.willMove(toParent: nil); old.view.removeFromSuperview(); old.removeFromParent()
        }
        let hosting = UIHostingController(rootView: root)
        addChild(hosting)
        hosting.view.frame = view.bounds
        hosting.view.backgroundColor = .systemBackground   // 89: never a transparent (blank) sheet while the first frame renders
        hosting.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(hosting.view)
        hosting.didMove(toParent: self)
        hosted = hosting
    }

    // MARK: one-time codes (iOS 18+): the AutoFill sheet in code mode, locked first (PI-S07b), then the codes (PI-S07)

    override func prepareOneTimeCodeCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        Self.logIdentifiers("codes", serviceIdentifiers)
        presentList(page: Self.page(serviceIdentifiers) ?? SitePage(host: "", path: ""), recordIdentifier: nil, codes: true)
    }

    // MARK: text insertion (iOS 18+): "AutoFill > Passwords" in any text field; pick an item, then the field to insert

    /// Needs `ProvidesTextToInsert` in the extension's Info.plist. Not tied to a site: the sheet lists every item
    /// (logins, cards, notes), then the fields of the one picked. Locked first, like every other sheet.
    override func prepareInterfaceForUserChoosingTextToInsert() {
        presentList(page: SitePage(host: "", path: ""), recordIdentifier: nil, text: true)
    }

    // MARK: save request (iOS 26.2): a new login is saved after unlock, a changed password asks first (PI-S09, S09b, 09l)

    /// The vault is locked every time the extension starts, so a save always needs the sheet.
    @available(iOS 26.2, *)
    override func performWithoutUserInteractionIfPossible(savePasswordRequest: ASSavePasswordRequest) {
        // 130: the same sign-up was saved a moment ago (iOS sends a second request): done, no sheet, no Face ID.
        if Self.isDuplicateSave(savePasswordRequest, entry: "silent") {
            extensionContext.completeSavePasswordRequest(completionHandler: nil)
            return
        }
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }

    @available(iOS 26.2, *)
    private static func isDuplicateSave(_ r: ASSavePasswordRequest, entry: String) -> Bool {
        let hit = SaveMarker.isRecent(origin: r.serviceIdentifier.identifier, password: r.credential.password)
        AutoFillModel.textLog.notice("save request entry=\(entry) event=\(String(describing: r.event)) host=\(r.serviceIdentifier.identifier, privacy: .public) hasUser=\(!r.credential.user.isEmpty) markerMatched=\(hit)")
        return hit
    }

    @available(iOS 26.2, *)
    override func prepareInterface(for savePasswordRequest: ASSavePasswordRequest) {
        Self.logIdentifiers("save", [savePasswordRequest.serviceIdentifier])
        if Self.isDuplicateSave(savePasswordRequest, entry: "interface") {
            extensionContext.completeSavePasswordRequest(completionHandler: nil)
            return
        }
        // A generated password filled into a form (ours below, or iOS's own suggestion): it is saved as a login right away, so it
        // is never lost if the form is not submitted. The later submit asks again and finds it saved (saveChoice).
        // An untrusted identifier (an App ID) is never stored as the login's website: the login is saved without one.
        let page = Self.page([savePasswordRequest.serviceIdentifier]) ?? SitePage(host: "", path: "")
        let title = savePasswordRequest.title?.trimmingCharacters(in: .whitespacesAndNewlines)
        let req = AFSaveRequest(user: savePasswordRequest.credential.user, password: savePasswordRequest.credential.password,
                                title: title?.isEmpty == false ? title : nil,
                                interactive: savePasswordRequest.event != .generatedPasswordFilled,
                                origin: savePasswordRequest.serviceIdentifier.identifier)
        presentList(page: page, recordIdentifier: nil, save: req, saved: { [weak self] in
            self?.extensionContext.completeSavePasswordRequest(completionHandler: nil)
        }, app: Self.app([savePasswordRequest.serviceIdentifier]))
    }

    // MARK: generated passwords (iOS 26.2): the sign-up field's "Strong Password" asks Pass for one

    /// No sheet and nothing saved here: iOS fills the password, then sends a save request with `.generatedPasswordFilled`,
    /// and that one saves it (prepareInterface(for: savePasswordRequest)). Needs `SupportsGeneratePasswordCredentials`
    /// (and `...WithUI` false) in the extension's Info.plist, which project.yml adds after the build.
    @available(iOS 26.2, *)
    override func performWithoutUserInteraction(generatePasswordsRequest: ASGeneratePasswordsRequest) {
        let results = Self.generatedPasswords(rules: generatePasswordsRequest.passwordFieldPasswordRules ?? generatePasswordsRequest.passwordRulesFromQuirks)
        guard !results.isEmpty else {
            extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.failed.rawValue))
            return
        }
        extensionContext.completeGeneratePasswordRequest(results: results, completionHandler: nil)
    }

    /// A strong password (all character classes) and one without symbols, both from the crate.
    @available(iOS 26.2, *)
    nonisolated static func generatedPasswords(rules: String? = nil) -> [ASGeneratedPassword] {
        var out: [ASGeneratedPassword] = []
        let strong = generatorSpec(rules: rules, symbols: true), plain = generatorSpec(rules: rules, symbols: false)
        if let p = try? generatePassword(spec: strong) {
            out.append(ASGeneratedPassword(kind: .strong, value: p))
        }
        if let p = try? generatePassword(spec: plain) {
            out.append(ASGeneratedPassword(kind: .alphanumeric, value: p))
        }
        return out
    }

    /// The site's password rules (Apple's grammar, "minlength: 8; maxlength: 16; required: lower; allowed: digit") as a spec:
    /// length 20 kept inside min/max, a class left out when the rules never mention it, symbols only when asked for and allowed.
    nonisolated static func generatorSpec(rules: String?, symbols: Bool) -> GeneratorSpec {
        var length = 20, lower = true, upper = true, digits = true, sym = symbols
        if let rules = rules?.lowercased(), !rules.isEmpty {
            var minLen = 0, maxLen = Int.max
            for part in rules.split(separator: ";") {
                let kv = part.split(separator: ":", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
                guard kv.count == 2 else { continue }
                if kv[0] == "minlength" { minLen = Int(kv[1]) ?? 0 } else if kv[0] == "maxlength" { maxLen = Int(kv[1]) ?? Int.max }
            }
            length = max(min(length, maxLen), minLen)
            let allowed = rules.split(separator: ";").filter { $0.contains("required") || $0.contains("allowed") }.joined(separator: ";")
            if !allowed.isEmpty {
                lower = allowed.contains("lower") || allowed.contains("ascii-printable") || allowed.contains("unicode")
                upper = allowed.contains("upper") || allowed.contains("ascii-printable") || allowed.contains("unicode")
                digits = allowed.contains("digit") || allowed.contains("ascii-printable") || allowed.contains("unicode")
                let symbolsAllowed = allowed.contains("special") || allowed.contains("ascii-printable") || allowed.contains("unicode")
                    || allowed.contains("[")
                sym = sym && symbolsAllowed
                if !(lower || upper || digits) { lower = true }
            }
        }
        return GeneratorSpec(length: UInt32(length), lowercase: lower, uppercase: upper, digits: digits, symbols: sym)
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
        // Pass makes ES256 keys only: a request whose algorithms leave it out fails before any unlock.
        guard let req = registrationRequest as? ASPasskeyCredentialRequest, PasskeyModel.supportsES256(req) else {
            extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.failed.rawValue))
            return
        }
        presentPasskey(.register(req))
    }

    /// A page that asks for a passkey or a password opened the sheet: the passkeys for the rp first (PI-09i), then
    /// "Use a password instead" (or no passkey for the site) shows the password logins as `prepareCredentialList(for:)`
    /// does, on the same unlock.
    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier],
                                        requestParameters: ASPasskeyCredentialRequestParameters) {
        let rp = requestParameters.relyingPartyIdentifier
        // The rp is checked by iOS (the Safari origin or the app's associated domain): it stands in for an untrusted identifier.
        let page = Self.page(serviceIdentifiers) ?? SitePage(host: Site.host(of: rp) ?? rp, path: "")
        presentPasskey(.assert(rp: rp, clientDataHash: requestParameters.clientDataHash,
                               allowed: requestParameters.allowedCredentials, credentialID: nil)) { [weak self] m in
            let cached = !m.isLocal
            m.passwordFallback = { [weak self] session, record in
                self?.passkeyModel = nil
                self?.presentList(page: page, recordIdentifier: record, session: session, cached: cached)
            }
        }
    }

    /// The system already picked one credential (QuickType): a password, a one-time code (the code is made after the
    /// unlock, from the login the record names) or a passkey; unlock, then fill or sign.
    override func prepareInterfaceToProvideCredential(for credentialRequest: ASCredentialRequest) {
        if let req = credentialRequest as? ASOneTimeCodeCredentialRequest,
           let id = req.credentialIdentity as? ASOneTimeCodeCredentialIdentity {
            presentList(page: Self.page([id.serviceIdentifier]) ?? SitePage(host: "", path: ""),
                        recordIdentifier: id.recordIdentifier, codes: true)
            return
        }
        if let req = credentialRequest as? ASPasswordCredentialRequest,
           let id = req.credentialIdentity as? ASPasswordCredentialIdentity {
            // A linked app's identity (`.app`): the record is filled, and the use is recorded for that app.
            presentList(page: Self.page([id.serviceIdentifier]) ?? SitePage(host: "", path: ""),
                        recordIdentifier: id.recordIdentifier, app: Self.app([id.serviceIdentifier]))
            return
        }
        guard let req = credentialRequest as? ASPasskeyCredentialRequest,
              let id = req.credentialIdentity as? ASPasskeyCredentialIdentity else {
            extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: ASExtensionError.failed.rawValue))
            return
        }
        let record = id.recordIdentifier
        presentPasskey(.assert(rp: id.relyingPartyIdentifier, clientDataHash: req.clientDataHash,
                               allowed: [id.credentialID], credentialID: id.credentialID)) { $0.wantedRecord = record }
    }

    override func provideCredentialWithoutUserInteraction(for credentialRequest: ASCredentialRequest) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }

    private func presentPasskey(_ op: PasskeyOp, configure: ((PasskeyModel) -> Void)? = nil) {
        let m = PasskeyModel(
            op: op,
            completeRegistration: { [weak self] c in self?.extensionContext.completeRegistrationRequest(using: c) },
            completeAssertion: { [weak self] a in self?.extensionContext.completeAssertionRequest(using: a) },
            done: { [weak self] r in
                if case .failure(let e) = r { self?.extensionContext.cancelRequest(withError: e) }
            })
        configure?(m)
        passkeyModel = m
        embed(Themed { PasskeySheet().environmentObject(m) })
        startWhenVisible { await m.start() }
    }

    /// No silent fill: the vault is locked every time the extension starts.
    override func provideCredentialWithoutUserInteraction(for credentialIdentity: ASPasswordCredentialIdentity) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }
}

/// One login as the sheet shows it. At rest it holds the title, user name, websites and ids only: `password` is empty
/// and `totp` is nil, and the password of the row that is picked is read from the open session (`AutoFillModel.choose`).
/// Exceptions, both only while they are needed: one-time-code mode keeps each login's TOTP secret (the rows show live
/// codes); a save request keeps the password of the logins for the asking site (the request compares it).
struct AFItem: Identifiable, Hashable {
    let id: String
    let title: String
    let user: String
    let password: String
    let urls: [String]
    var vaultId: String = ""
    /// The login's TOTP secret or otpauth URI, nil when it has none or is not kept (PI-S07). Never logged.
    var totp: String? = nil
    /// The login has a one-time code, whether or not the secret is kept here.
    let hasCode: Bool
    /// The row's second line: the user name, else the title (`PassItem.identityLabel`). The fill still hands over `user`.
    var label: String { user.isEmpty ? title : user }
    /// The passkeys the login holds (public fields only), for the "Passkey available" row of the password list.
    var passkeys: [AFPasskey] = []
    /// The item's type ("login", "card", "note", ...): text-insertion mode lists every type.
    var type: String = "login"
    /// The App IDs linked to the login (item key `apps`): Best match in those apps.
    var apps: [String] = []

    init(id: String, title: String, user: String, password: String, urls: [String], vaultId: String = "",
         totp: String? = nil, hasCode: Bool? = nil, passkeys: [AFPasskey] = [], type: String = "login", apps: [String] = []) {
        self.passkeys = passkeys; self.type = type; self.apps = apps
        self.id = id; self.title = title; self.user = user; self.password = password; self.urls = urls
        self.vaultId = vaultId; self.totp = totp
        self.hasCode = hasCode ?? (totp?.isEmpty == false)
    }
}

struct AFPasskey: Hashable { let rpId: String; let userName: String }

/// One field of an item the text-insertion sheet can insert. `value` is the text (for a code, the TOTP secret); never logged.
struct AFTextOption: Identifiable, Hashable, Sendable {
    let id: String
    let label: String
    let value: String
    /// Shown as dots until inserted (passwords, hidden fields, notes).
    let secret: Bool
    var isCode = false

    /// Username, password, one-time code, then the other fields (card number, ...), then the note; empty ones left out.
    static func options(_ item: PassItem) -> [AFTextOption] {
        var out: [AFTextOption] = []
        let userId = item.userField?.id, passId = item.passwordField?.id
        if let u = item.userField, !u.value.isEmpty { out.append(AFTextOption(id: u.id, label: String(localized: "Username"), value: u.value, secret: false)) }
        if let p = item.passwordField, !p.value.isEmpty { out.append(AFTextOption(id: p.id, label: String(localized: "Password"), value: p.value, secret: true)) }
        if let t = item.totp, !t.isEmpty {
            out.append(AFTextOption(id: "totp", label: String(localized: "One-time code"), value: t, secret: false, isCode: true))
        }
        for f in item.fields where f.id != userId && f.id != passId && !f.value.isEmpty {
            out.append(AFTextOption(id: f.id, label: f.name, value: f.value, secret: f.kind == "hidden"))
        }
        if !item.notes.isEmpty { out.append(AFTextOption(id: "notes", label: String(localized: "Note"), value: item.notes, secret: true)) }
        return out
    }
}

/// What `AutoFillModel.logins` keeps of the secrets (see `AFItem`).
struct AFKeep: Sendable {
    var totp = false
    /// Text insertion: every item type, not only the login-bearing ones.
    var allTypes = false
    /// A save request: keep the password of the logins whose websites match this page.
    var passwordsFor: SitePage? = nil
    /// A save request from an app with no website: keep the password of the logins linked to this App ID.
    var passwordsForApp: String? = nil
}

/// The extension's side of `CodeOrder`: the system's own list call answers nothing in here, so the codes come from the open sheet's logins.
nonisolated extension CodeOrder {
    /// The code identities of every login on `host`'s website, with their normal ranks (`PasskeyIdentities.buildOneTimeCodes`).
    static func codes(_ logins: [AFItem], usages: [LoginUsage], host: String) -> [RankBoost.Entry] {
        logins.filter(\.hasCode).flatMap { i -> [RankBoost.Entry] in
            var at: [String: Int] = [:]
            for u in i.urls {
                guard let h = Site.host(of: u), RankBoost.related(h, host) else { continue }
                let used = usages.first { $0.vaultId == i.vaultId }?.lastUsed(itemId: i.id, host: h)
                at[h] = max(at[h] ?? 0, LoginRank.quickTypeRank(savedURL: u, lastUsedHere: used))
            }
            return at.map { RankBoost.Entry(host: $0.key, record: "\(i.vaultId)/\(i.id)", label: i.label, code: true, base: $0.value) }
        }
    }

    /// For the fill: waits (at most `timeout`) so the order is stored before the fill is handed over.
    static func storeAndWait(_ codes: [RankBoost.Entry], first: String, timeout: TimeInterval) {
        let sem = DispatchSemaphore(value: 0)
        Task.detached { await store(codes, first: first); sem.signal() }
        _ = sem.wait(timeout: .now() + timeout)
    }
}

/// What a save request carries (iOS 26.2). The password is never logged.
struct AFSaveRequest {
    let user: String
    let password: String
    /// The request's own title, nil when it has none (the new login is then named after the registrable domain).
    let title: String?
    /// False for iOS's `.generatedPasswordFilled` event: it must not ask the person anything (Apple's doc), so it saves at once.
    var interactive = true
    /// The request's service identifier, for the just-saved marker (SaveMarker).
    var origin = ""
}

@MainActor
final class AutoFillModel: ObservableObject {
    /// `handOver`: the extension cannot open the vault itself (no Face ID secret, or a seal in the old format); only the app
    /// runs the password KDF and reseals. The extension never asks for the password.
    enum Phase: Equatable { case locked, handOver, loading, ready, error(String) }
    /// F6: an error ends what was unlocked; "Try again" unlocks and reads afresh.
    @Published var phase: Phase = .locked { didSet { if case .error = phase { dropUnlocked() } } }
    @Published var all: [AFItem] = [] { didSet { stale = true } }
    /// The vaults' usage records (one per vault), loaded with the logins.
    @Published var usages: [LoginUsage] = [] { didSet { stale = true } }
    @Published var searching = false
    @Published var query = ""
    @Published var faceIdFailed = false
    /// Face ID is offered for the offline vault until the first prompt says it is unavailable (no way to ask
    /// the keychain without prompting).
    @Published private var localFaceIdGone = false
    /// 73: no Face ID / passcode secret exists at all (never turned on in Pass): the hand-over says so (text and Cancel only).
    @Published private(set) var noSecret = false

    enum Mode { case passwords, codes, save, text }
    /// `.codes` after prepareOneTimeCodeCredentialList: the sheet lists one-time codes (PI-S07). `.save` for a save
    /// request: the sheet asks before it overwrites a saved password (PI-S09).
    var mode: Mode = .passwords { didSet { stale = true } }

    enum SaveStep: Equatable { case pick, confirm, done, form, saved }
    /// The login the "Saved" moment shows (title, user name, site); nil falls back to the request.
    @Published var savedEntry: AFItem?
    /// The save request being handled (`.save` mode only).
    var saveRequest: AFSaveRequest?
    /// Ends the save request as saved (new login written, password updated and Done tapped, or nothing to change).
    var completeSave: (() -> Void)?
    @Published var saveStep: SaveStep = .confirm
    /// PI-09l: the logins saved for the site when the request carries no user name.
    @Published var saveCandidates: [AFItem] = []
    /// The login PI-S09 asks about (PI-09l: the ticked row).
    @Published var saveTarget: AFItem?
    @Published var saving = false
    /// The error state is a failed save, not a failed unlock.
    @Published var saveFailed = false
    /// `.form` step (106): the new login's whole item form, prefilled from the request.
    @Published var saveForm: AFEditorHost?
    @Published var saveDraft: Draft?
    /// The error belongs to one item (nothing to fill, gone), not to the vault: the sheet's title says so.
    @Published var itemError = false
    /// Hands the picked login's current code back (code mode only).
    var pickCode: ((String) -> Void)?
    /// Hands the chosen field's text back to the text field (text mode only).
    var pickText: ((String) -> Void)?
    /// Text mode: the item whose fields are listed, and those fields. Values live here only until a pick, Cancel or a lock.
    @Published var textItem: AFItem?
    @Published var textOptions: [AFTextOption] = []

    /// QuickType pick: "<vaultId>/<itemId>" of the login to fill as soon as the vault opens.
    var wantedRecord: String?
    var isLocal: Bool
    let host: String
    /// The asking page's scheme and effective port (F2: Best match and the fill without a tap need the same origin).
    let scheme: String
    let port: Int?
    /// The asking page's path ("" for an app or a bare domain); the sheet's host line is host + path.
    var path = ""
    /// An app with no trusted website (iOS 26.2's `.app` identifier, `CredentialProviderViewController.app`): its linked
    /// logins are the Best match, and a pick links the App ID to the login. nil on a website.
    var app: AppPage? { didSet { stale = true } }
    let pick: (String, String) -> Void
    let cancel: () -> Void
    private let store = KeyStore()
    private let fetch: URLSessionFetch
    private let session: PassSession
    /// The unlocked session, held from unlock until a pick or Cancel so the use can be written (then locked).
    private var openSession: PassSession?
    private var finishing = false
    /// The picked row's password is being read from the session.
    private var picking = false
    /// "Add <host> to <title>?": the picked login (user and password already read) waits for the answer.
    struct AddSitePrompt: Identifiable { let item: AFItem; let user: String; let password: String; var id: String { item.id } }
    @Published var addSitePrompt: AddSitePrompt?
    /// The site just added to the login (the checkmark shows while it is set), then the fill follows.
    @Published var addedSite: String?
    /// The host the "Add ... to this login" button names: with its port when the page has a non-default one.
    var hostLabel: String { page.savedHost }
    /// The write of "Add and fill" is running.
    private var addingSite = false
    /// Set when "Add and fill" could not write: the fill still went ahead.
    @Published var addSiteFailed: AddSitePrompt?

    init(host: String, scheme: String = "https", port: Int? = 443,
         pick: @escaping (String, String) -> Void, cancel: @escaping () -> Void) {
        var h = host, sc = scheme, pt = port
        #if DEBUG
        let seedPage = Self.debugSeed.map { _ in
            Site.page(of: ProcessInfo.processInfo.environment["BB_AUTOFILL_SEED_PAGE"] ?? "https://github.com/orgs/acme/x") ?? SitePage(host: "github.com", path: "")
        }
        if let seedPage { h = seedPage.host; sc = seedPage.scheme; pt = seedPage.port }
        #endif
        self.host = h; self.scheme = sc; self.port = pt; self.pick = pick; self.cancel = cancel
        let base = (Bundle.main.object(forInfoDictionaryKey: "BBApiBase") as? String) ?? "https://api.beebeeb.io/api"
        fetch = URLSessionFetch(base: base)
        session = PassSession.signedOut(fetch: fetch)
        isLocal = localExists(storage: GroupStorage.shared)
        #if DEBUG
        if let seed = Self.debugSeed, let seedPage { applyDebugSeed(seed, page: seedPage) }
        #endif
    }

    #if DEBUG
    /// pass-ios-launch 06 proof (driver T06), with `BB_AUTOFILL_PREVIEW=T06`: `BB_AUTOFILL_SEED` = `T06` (the suggestion
    /// sheet), `T06-codes` (the one-time-code sheet) or `T06-store` (also writes the seed's identities to the system
    /// store and shows the read-back counts), or `demo-vaults` (the demo stage's offline vault, driver T01 of
    /// pass-ios-items-autofill). The 5 seeded logins come through `Decode.items` and `afItems` like a real vault's;
    /// nothing is written to a vault. `BB_AUTOFILL_SEED_PAGE` sets the asking page.
    private static var debugSeed: String? { ProcessInfo.processInfo.environment["BB_AUTOFILL_SEED"] }
    private var debugPage: SitePage?
    /// `T06-store`: the store report (counts only).
    @Published var debugNote = ""

    private func applyDebugSeed(_ seed: String, page: SitePage) {
        // pass-ios-items-autofill 01 (driver T01): the `-BBDebugStage demo-vaults` offline vault, opened with its throwaway
        // password and read through `logins`/`afItems` like a real unlock (the 3 imported-shape logins included).
        if seed == "demo-vaults" {
            debugPage = page
            Task { await openLocalDebug(password: "debug-pw-1234") }
            return
        }
        let s = PasskeyIdentities.debugT06Seed()
        all = Self.afItems(s.items, keepTotp: seed == "T06-codes"); usages = [s.usage]; debugPage = page
        if seed == "T06-codes" { mode = .codes }
        rebuildIfStale(); phase = .ready
        if seed == "T06-store" { Task { debugNote = await PasskeyIdentities.debugT06StoreReport() } }
    }
    #endif

    /// Signed in to Pass through Drive: Pass's own linked copy opens with the Face ID / passcode secret and
    /// there is no password to type (PI-09, linked).
    var isLinked: Bool { !isLocal && store.signInKind == .drive }
    var hasFaceId: Bool { isLocal ? !localFaceIdGone : (isLinked || store.faceIdEnabled) }
    var signedIn: Bool { isLocal || isLinked || store.sealed != nil }
    /// The linked copy is gone: show the "open Pass" message, nothing to retry here.
    @Published var linkedGone = false

    private static let localFaceCredential = "face-id"

    var page: SitePage {
        #if DEBUG
        if let debugPage { return debugPage }
        #endif
        return SitePage(host: host, path: path, scheme: scheme, port: port)
    }
    private var unlockReason: String {
        switch mode {
        case .save: return String(localized: "Unlock Pass to save a password")
        case .codes: return String(localized: "Unlock Pass to fill a one-time code")
        case .text: return String(localized: "Unlock Pass to insert text")
        case .passwords: return String(localized: "Unlock Pass to fill a login")
        }
    }
    /// The suggestions in the ranking rule's order and sections (SiteMatch.swift). Made once per page and login list
    /// in `rebuild()`, never in the sheet's `body`.
    var ranked: RankedSections { rebuildIfStale(); return rankedCache }
    /// The list was opened from "Use a password instead": the passkey sheet just showed the passkeys, no row for them.
    var hidePasskeyRow = false
    /// A password-only request for a site that has a passkey in the vault: one small "Passkey available" row first.
    var passkeysHere: [(item: AFItem, passkey: AFPasskey)] {
        guard mode == .passwords, !hidePasskeyRow, !host.isEmpty else { return [] }
        return all.flatMap { i in i.passkeys.filter { Self.matches([$0.rpId], host: host) }.map { (i, $0) } }
    }
    var byId: [String: AFItem] { rebuildIfStale(); return byIdCache }
    /// Code mode: the logins with a code that match the page, in the ranking rule's order.
    var codeLogins: [AFItem] { rebuildIfStale(); return codeLoginsCache }
    private var rankedCache = RankedSections(best: [], recent: [], other: [], site: "")
    private var byIdCache: [String: AFItem] = [:]
    private var codeLoginsCache: [AFItem] = []
    /// `all`, `usages` or `mode` changed since the caches were made (a load, the debug seed, a preview frame).
    private var stale = true

    private func rebuildIfStale() { if stale { stale = false; rebuild() } }

    private func rebuild() {
        let inputs = all.map { RankInput(id: $0.id, vaultId: $0.vaultId, title: $0.title, urls: $0.urls, apps: $0.apps) }
        if let app, mode == .passwords { rankedCache = LoginRank.sections(inputs, app: app, usage: usages) }
        else { rankedCache = LoginRank.sections(inputs, page: page, usage: usages) }
        byIdCache = Dictionary(all.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        guard mode == .codes else { codeLoginsCache = []; return }
        let pinned = LastFill.current(host: page.host).flatMap { l in all.first { $0.id == l.itemId && $0.vaultId == l.vaultId && $0.hasCode } }
        let withCode = all.filter { $0.hasCode }
        let ids = Dictionary(withCode.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let codeInputs = withCode.map { RankInput(id: $0.id, vaultId: $0.vaultId, title: $0.title, urls: $0.urls) }
        codeLoginsCache = LoginRank.ordered(codeInputs, page: page, usage: usages).filter { $0.tier != .usedHere }.compactMap { ids[$0.id] }
            .filter { r in r.urls.contains { Site.offersCode(saved: $0, onHost: page.host) } }
        // The login just filled here (under 3 minutes ago) goes first, even though "used here" logins are left out above.
        if let pinned { codeLoginsCache = [pinned] + codeLoginsCache.filter { $0.id != pinned.id || $0.vaultId != pinned.vaultId } }
    }
    var searchResults: [AFItem] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        if q.isEmpty, mode == .text, let l = LastFill.current(host: ""), let i = all.firstIndex(where: { $0.id == l.itemId && $0.vaultId == l.vaultId }) {
            var a = all; a.insert(a.remove(at: i), at: 0); return a   // a plain text field: the login just filled is first
        }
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
    /// `addSite`: the person tapped "Add <host> to this login" on a row that does not match the page; the website is saved
    /// first (the existing write), then the login is filled. Without it a non-matching pick fills at once.
    func choose(_ r: AFItem, addSite: Bool = false) {
        guard !finishing, !picking else { return }
        // No open session (the debug seeds): the row holds what it holds.
        guard let s = openSession else {
            let (user, password) = (r.user, r.password)
            fillTotp = Self.codeSecret(totp: r.totp, urls: r.urls, host: page.host)
            finish(r) { [weak self] in self?.fillLogin(user, password) }
            return
        }
        picking = true
        let cache = readsCache, changed = refreshed.contains("\(r.vaultId)/\(r.id)")
        Task {
            let read = await Task.detached(priority: .userInitiated) { Self.readLogin(s, r, cache: cache, changed: changed) }.value
            picking = false
            switch read {
            case .found(let user, let password, let totp):
                fillTotp = Self.codeSecret(totp: totp, urls: r.urls, host: page.host)
                if let app, mode == .passwords, !r.apps.contains(app.id) {
                    // First pick in this app: link its App ID to the login (silently; a failed write still fills).
                    picking = true
                    await linkApp(s, r, app: app)
                    picking = false
                    finish(r) { [weak self] in self?.fillLogin(user, password) }
                } else if addSite, Site.needsWebsite(urls: r.urls, page: page) {
                    addSitePrompt = AddSitePrompt(item: r, user: user, password: password)
                    answerAddSite(add: true)
                } else {
                    finish(r) { [weak self] in self?.fillLogin(user, password) }
                }
            case .noPassword:
                // Neither a user name nor a password: nothing to hand iOS. An item-level message, not a vault failure.
                s.lock(); openSession = nil
                itemError = true
                phase = .error(String(localized: "This item has no user name or password to fill. Choose another item."))
            case .gone:
                s.lock(); openSession = nil
                itemError = true
                phase = .error(String(localized: "This login is no longer in your vault."))
            }
        }
    }

    /// Writes `app` into the login's `apps` (`AppLinks.linked`, one merged save; the offline vault's session writes its
    /// local store), then rewrites the QuickType identities so the app offers this login next time. Never throws: a
    /// read-only vault, a login gone or no network only means it is not linked.
    private func linkApp(_ s: PassSession, _ r: AFItem, app: AppPage) async {
        let linked: Bool = await Task.detached(priority: .userInitiated) {
            (try? Self.writeAppLink(s, target: r, app: app)) != nil
        }.value
        if linked { await PasskeyIdentities.sync(session: s) }
    }

    nonisolated static func writeAppLink(_ s: PassSession, target: AFItem, app: AppPage) throws {
        let json = try s.pullItems(vaultId: target.vaultId, since: 0)
        guard let o = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              let rows = o["items"] as? [[String: Any]],
              let e = rows.first(where: { $0["id"] as? String == target.id && ($0["deleted"] as? Bool) != true }),
              let item = e["item"] as? [String: Any], item["trashed"] == nil else {
            throw PassFfiError.Failed(message: String(localized: "This login is no longer in your vault."))
        }
        let next = AppLinks.linked(item, app: app, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard (next["apps"] as? [Any])?.count != (item["apps"] as? [Any])?.count else { return }   // already linked
        guard let j = PasskeyModel.json(next) else { throw PassFfiError.Failed(message: String(localized: "Something went wrong.")) }
        _ = try s.saveItemMerged(vaultId: target.vaultId, itemId: target.id, itemJson: j)
    }

    /// The answer to the prompt: "Add and fill" writes the page's website into the login first (a failure still fills),
    /// "Just fill" only fills.
    func answerAddSite(add: Bool) {
        guard let p = addSitePrompt, !addingSite else { return }
        addSitePrompt = nil
        guard add, let s = openSession else { fillAfterAddSite(p); return }
        addingSite = true
        let pg = page
        Task {
            let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
                Result { try Self.writePassword(s, target: p.item, password: nil, website: pg) }
            }.value
            addingSite = false
            if case .failure = result { addSiteFailed = p; return }
            // 114: a short checkmark says the site was added, then the user name and the password fill.
            addedSite = pg.savedHost
            try? await Task.sleep(for: .milliseconds(900))
            addedSite = nil
            fillAfterAddSite(p)
        }
    }

    /// The write failed and the person saw it: fill anyway.
    func fillAfterAddSite(_ p: AddSitePrompt) {
        addSiteFailed = nil
        finish(p.item) { [weak self] in self?.fillLogin(p.user, p.password) }
    }

    /// Dismissing the dialog (Cancel, tap outside): back to the list, nothing filled.
    func dismissAddSite() { if !addingSite { addSitePrompt = nil } }

    enum LoginRead: Sendable { case found(user: String, password: String, totp: String?), noPassword, gone }

    /// The TOTP secret of the login being filled (nil: it has none). Only held until `fillLogin`; never logged.
    var fillTotp: String?

    /// Hands the login back, after putting its current one-time code on the pasteboard when it has a TOTP secret (iOS shows the
    /// code bar only for a field it knows is a code field; after the password fill the next screen's code field can paste it).
    /// The credential handed to iOS: the login's user name and password as read, never one without the other (115).
    nonisolated static func credential(user: String, password: String) -> ASPasswordCredential {
        ASPasswordCredential(user: user, password: password)
    }

    private func fillLogin(_ user: String, _ password: String) {
        if let t = fillTotp { Self.copyCode(secret: t) }
        fillTotp = nil
        pick(user, password)
    }

    /// The secret to copy after a fill: only when one of the login's saved sites offers a code on the page's host
    /// (a login matched by registrable domain, "used here" or search does not); nothing for an empty host.
    nonisolated static func codeSecret(totp: String?, urls: [String], host: String) -> String? {
        guard let t = totp, !t.isEmpty, !host.isEmpty, urls.contains(where: { Site.offersCode(saved: $0, onHost: host) }) else { return nil }
        return t
    }

    /// Pasteboard options of a copied code: this device only (no Universal Clipboard), gone after 60 seconds.
    nonisolated static func codeOptions(now: Date) -> [UIPasteboard.OptionsKey: Any] {
        [.localOnly: true, .expirationDate: now.addingTimeInterval(60)]
    }

    /// This device only (no Universal Clipboard), gone after 60 seconds. Nothing is copied for a missing or unreadable secret.
    nonisolated static func copyCode(secret: String, now: Date = .now, board: UIPasteboard = .general) {
        guard !secret.isEmpty,
              let c = try? totpState(secretOrUri: secret, unixSecs: UInt64(max(0, now.timeIntervalSince1970))) else { return }
        board.setItems([["public.utf8-plain-text": c.code]],
                       options: codeOptions(now: now))
    }

    /// The picked login's user name and password (`PassItem.username` / `password`, the CredentialFields rule), read from
    /// the vault's sealed copy on this iPhone (`ItemCache`), so a pick works offline and pulls nothing. The network is
    /// asked only when the copy misses the login, or when the changes pulled after the sheet showed touched it (`changed`):
    /// then the changes since the copy's revision, or the whole vault without a copy. Offline, a changed login falls back
    /// to the copy. Nothing else of the vault outlives this call.
    /// What a pick hands back. A login with a user name and no password (a passkey-only item, a 2FA-only one with a user
    /// name) fills the user name with an empty password: never an error. Only an item with neither has nothing to fill.
    nonisolated static func loginRead(user: String?, password: String?, totp: String?) -> LoginRead {
        let u = user ?? "", p = password ?? ""
        if u.isEmpty && p.isEmpty { return .noPassword }
        return .found(user: u, password: p, totp: totp)
    }

    nonisolated static func readLogin(_ s: PassSession, _ r: AFItem, cache: Bool, changed: Bool) -> LoginRead {
        func read(_ item: PassItem) -> LoginRead {
            Self.loginRead(user: item.username, password: item.password, totp: item.totp)
        }
        return autoreleasepool {
            let copy = cache ? ItemCache.load(session: s, vaultId: r.vaultId) : nil
            let held = copy?.items.first { $0.id == r.id }
            if let held, !changed { return read(held.item) }
            guard let json = try? s.pullItems(vaultId: r.vaultId, since: copy?.revision ?? 0) else {
                return held.map { read($0.item) } ?? .gone
            }
            if let live = try? Decode.items(json, vault: r.vaultId).first(where: { $0.id == r.id }) { return read(live.item) }
            // Pulled but not live: trashed or deleted since the copy (it is in the changes), or never there.
            if let held, let d = try? ItemCache.rows(json), !d.rows.contains(where: { $0.id == r.id }) { return read(held.item) }
            return .gone
        }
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
        guard let s, !host.isEmpty || app != nil else { s?.lock(); deliver(); return }
        var u = usages.first { $0.vaultId == r.vaultId } ?? LoginUsage(vaultId: r.vaultId)
        if let app, host.isEmpty { u.record(itemId: r.id, app: app) } else { u.record(itemId: r.id, page: page) }
        if mode == .passwords { LastFill.record(itemId: r.id, vaultId: r.vaultId, host: host) }
        let (usage, vault) = (u, r.vaultId)
        // 105: the code the QuickType bar offers next is the filled login's (a one-tap fill ends here as well as a list pick).
        let boost: (item: AFItem, host: String)? = (mode == .passwords && !host.isEmpty) ? (r, host) : nil
        let codes = boost == nil ? [] : CodeOrder.codes(all, usages: usages.filter { $0.vaultId != vault } + [usage], host: host)
        let gate = FillGate()
        let fire: @Sendable () -> Void = {
            Task { @MainActor in if gate.fire() { deliver() } }
        }
        DispatchQueue.global(qos: .userInitiated).async {
            if let boost {
                let it = boost.item
                RankBoost.raiseAndWait(record: "\(it.vaultId)/\(it.id)", label: it.label, code: it.hasCode, urls: it.urls, host: boost.host, codes: codes, timeout: 0.7)
                if it.hasCode { CodeOrder.storeAndWait(codes, first: "\(it.vaultId)/\(it.id)", timeout: 0.7) }
                DispatchQueue.global().asyncAfter(deadline: .now() + LastFill.ttl + 1) { Task.detached { await RankBoost.lowerIfExpired() } }
            }
            usage.save(session: s, vaultId: vault)
            s.lock()
            fire()
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + 1.5, execute: fire)   // 1 s plus the code order's write (108)
    }

    // MARK: text insertion (iOS 18): pick an item, then one of its fields

    /// Reads the picked item from the open session (the sealed copy when it has one, as a login pick does) and lists its fields.
    func chooseForText(_ r: AFItem) {
        guard !finishing, !picking, let s = openSession else { return }
        picking = true
        let cache = readsCache, changed = refreshed.contains("\(r.vaultId)/\(r.id)")
        Task {
            let options = await Task.detached(priority: .userInitiated) {
                Self.readItem(s, r, cache: cache, changed: changed).map { AFTextOption.options($0) }
            }.value
            picking = false
            guard let options else {
                s.lock(); openSession = nil
                phase = .error(String(localized: "This item is no longer in your vault."))
                return
            }
            textOptions = options; textItem = r
        }
    }

    /// The item's decoded form, same lookup as `readLogin`.
    nonisolated static func readItem(_ s: PassSession, _ r: AFItem, cache: Bool, changed: Bool) -> PassItem? {
        autoreleasepool {
            let copy = cache ? ItemCache.load(session: s, vaultId: r.vaultId) : nil
            let held = copy?.items.first { $0.id == r.id }
            if let held, !changed { return held.item }
            guard let json = try? s.pullItems(vaultId: r.vaultId, since: copy?.revision ?? 0) else { return held?.item }
            if let live = try? Decode.items(json, vault: r.vaultId).first(where: { $0.id == r.id }) { return live.item }
            if let held, let d = try? ItemCache.rows(json), !d.rows.contains(where: { $0.id == r.id }) { return held.item }
            return nil
        }
    }

    /// Hands the chosen field's text to the text field. A code is made now, so it is the current one.
    func insert(_ o: AFTextOption) {
        guard let r = textItem else { return }
        var text = o.value
        if o.isCode {
            guard let c = try? totpState(secretOrUri: o.value, unixSecs: UInt64(max(0, Date.now.timeIntervalSince1970))) else { return }
            text = c.code
        }
        textOptions = []
        Self.textLog.notice("text insert: field tapped, code=\(o.isCode)")
        finish(r) { [weak self] in self?.pickText?(text) }
    }

    /// The row's current code and the seconds left, made from the secret at `now` (never stored or logged).
    nonisolated static func liveCode(secret: String, now: Date) -> TotpState? {
        guard !secret.isEmpty else { return nil }
        return try? totpState(secretOrUri: secret, unixSecs: UInt64(max(0, now.timeIntervalSince1970)))
    }

    /// Copies a plain field: this device only, gone after 60 seconds (as a code).
    nonisolated static func copyText(_ text: String, now: Date = .now, board: UIPasteboard = .general) {
        guard !text.isEmpty else { return }
        board.setItems([["public.utf8-plain-text": text]], options: codeOptions(now: now))
    }

    /// The copy icon of a field row: a code copies the current code. The sheet stays open.
    @Published var copiedId: String?
    func copy(_ o: AFTextOption) {
        if o.isCode { Self.copyCode(secret: o.value) } else { Self.copyText(o.value) }
        copiedId = o.id
        let id = o.id
        Task { try? await Task.sleep(nanoseconds: 2_000_000_000); if copiedId == id { copiedId = nil } }
    }

    /// The item row's site line: the first saved website, no scheme, no www, no trailing slash.
    nonisolated static func siteLine(_ urls: [String]) -> String? {
        guard var s = urls.first?.trimmingCharacters(in: .whitespaces), !s.isEmpty else { return nil }
        if let i = s.range(of: "://") { s = String(s[i.upperBound...]) }
        if s.hasPrefix("www.") { s.removeFirst(4) }
        while s.hasSuffix("/") { s.removeLast() }
        return s.isEmpty ? nil : s
    }

    /// Back from the field list to the item list.
    func backToItems() { textItem = nil; textOptions = [] }

    // MARK: one-time codes (PI-S07)

    func codeState(_ r: AFItem, now: Date) -> TotpState? {
        guard let secret = r.totp, !secret.isEmpty else { return nil }
        return try? totpState(secretOrUri: secret, unixSecs: UInt64(max(0, now.timeIntervalSince1970)))
    }

    // `codeLogins` (page, host, subdomain, registrable domain; in each group the most recently used here first, then
    // title) is made in `rebuild()`.

    /// Search covers every login with a code.
    var codeSearchResults: [AFItem] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return all.filter { $0.hasCode }
            .filter { q.isEmpty || $0.title.lowercased().contains(q) || $0.user.lowercased().contains(q) }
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

    /// The login a generated password was first saved as, per origin and password, so every later write of the same
    /// sign-up (the filled event, the submit) updates it instead of creating a second one. The list the extension reads
    /// can be a stale cache that lacks the new login, so the id is kept here: only for passwords Pass generated, only
    /// for a page with a host, in the shared keychain (never UserDefaults), as a hash (never the password), one hour.
    enum GeneratedLedger {
        nonisolated static let ttl: TimeInterval = 3600
        nonisolated static let service = "io.beebeeb.pass.generated-ledger"
        nonisolated static func key(origin: String, password: String) -> String {
            SHA256.hash(data: Data((origin.lowercased() + "\n" + password).utf8)).map { String(format: "%02x", $0) }.joined()
        }
        /// Where the entries live: the keychain item in the app's shared group; tests use a memory store.
        nonisolated protocol Store: AnyObject { func load() -> Data?; func save(_ d: Data?) }
        nonisolated final class KeychainStore: Store {
            nonisolated private var query: [CFString: Any] {
                [kSecClass: kSecClassGenericPassword, kSecAttrService: GeneratedLedger.service, kSecAttrAccount: "ledger"]
            }
            nonisolated func load() -> Data? {
                var r: CFTypeRef?
                let q = query.merging([kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne]) { $1 }
                return SecItemCopyMatching(q as CFDictionary, &r) == errSecSuccess ? r as? Data : nil
            }
            nonisolated func save(_ d: Data?) {
                SecItemDelete(query as CFDictionary)
                guard let d else { return }
                let q = query.merging([kSecValueData: d, kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlock]) { $1 }
                SecItemAdd(q as CFDictionary, nil)
            }
        }
        nonisolated static let keychain = KeychainStore()

        /// The old UserDefaults ledger (unsalted hashes, never purged): deleted.
        nonisolated static func dropLegacy() {
            guard let d = UserDefaults(suiteName: GroupStorage.groupId) else { return }
            for k in d.dictionaryRepresentation().keys where k.hasPrefix("gen.") { d.removeObject(forKey: k) }
        }

        nonisolated private static func entries(_ store: Store, now: Date) -> [String: [String]] {
            guard let d = store.load(), let all = try? JSONDecoder().decode([String: [String]].self, from: d) else { return [:] }
            return all.filter { _, a in a.count == 3 && Double(a[2]).map { now.timeIntervalSince1970 - $0 < ttl } == true }
        }
        nonisolated private static func write(_ e: [String: [String]], _ store: Store) {
            store.save(e.isEmpty ? nil : try? JSONEncoder().encode(e))
        }

        /// No host (an untrusted app identifier all share ""): nothing is written. Expired entries go on every call.
        nonisolated static func remember(page: SitePage, password: String, vault: String, id: String, now: Date = Date(), in store: Store = keychain) {
            if store === keychain { dropLegacy() }
            var e = entries(store, now: now)
            if !page.host.isEmpty { e[key(origin: page.origin, password: password)] = [vault, id, String(now.timeIntervalSince1970)] }
            write(e, store)
        }
        nonisolated static func recall(page: SitePage, password: String, now: Date = Date(), in store: Store = keychain) -> (vault: String, id: String)? {
            guard !page.host.isEmpty, let a = entries(store, now: now)[key(origin: page.origin, password: password)] else { return nil }
            return (a[0], a[1])
        }
        /// The sign-up is complete (the user name is written): the entry is no longer needed.
        nonisolated static func forget(page: SitePage, password: String, now: Date = Date(), in store: Store = keychain) {
            var e = entries(store, now: now)
            e[key(origin: page.origin, password: password)] = nil
            write(e, store)
        }
    }

    /// What a save request does once the vault is open, given the site's logins (best match first).
    enum SaveChoice: Equatable {
        case new                 // saved as a new login
        case done                // that password is already saved: nothing written
        case fillUser(AFItem)    // a generated password saved earlier has no user name yet: the submit adds it (and the website)
        case confirm(AFItem)     // PI-S09 asks about this login
        case pick([AFItem])      // PI-09l: the request names no user and the site has several logins
    }

    /// No login for the site: a new login. The password is already saved: nothing written. A login with the request's
    /// user name: PI-S09. A user name none of the site's logins has: a new login (a second account), never the pick
    /// list, so another user name's password is not overwritten. No user name: PI-S09 for one login, PI-09l for several.
    nonisolated static func saveChoice(matches: [AFItem], user: String, password: String, remembered: AFItem? = nil) -> SaveChoice {
        // This sign-up already saved the password as a login (first write): later writes only update it.
        if let g = remembered {
            let current = matches.first(where: { $0.id == g.id && $0.vaultId == g.vaultId }) ?? g
            if user.isEmpty || current.user.caseInsensitiveCompare(user) == .orderedSame { return .done }
            // Only a login that has no user name yet takes this one; another user name is a different login (the normal rules).
            if current.user.isEmpty { return .fillUser(current) }
        }
        guard !matches.isEmpty else { return .new }
        let named: [AFItem] = user.isEmpty ? matches : matches.filter { $0.user.caseInsensitiveCompare(user) == .orderedSame }
        if named.contains(where: { $0.password == password }) { return .done }
        // A generated password saved before the form was submitted has no user name yet: the submit finds it, no duplicate.
        // Same password, empty user name: the request's user name (when it has one) is written into that login.
        if let g = matches.first(where: { $0.user.isEmpty && $0.password == password }) { return user.isEmpty ? .done : .fillUser(g) }
        guard let t = named.first else { return .new }
        if user.isEmpty && matches.count > 1 { return .pick(matches) }
        return .confirm(t)
    }

    /// Runs once the vault is open: `saveChoice` over the site's logins.
    private func resolveSave(_ req: AFSaveRequest) {
        var scored: [(item: AFItem, score: Int)] = []
        for r in all { if let n = siteScore(r) { scored.append((r, n)) } }
        scored.sort { a, b in
            if a.score != b.score { return a.score > b.score }
            return a.item.title.localizedCaseInsensitiveCompare(b.item.title) == .orderedAscending
        }
        // An app with no website: its candidates are the logins linked to the App ID; the generated-password ledger is for websites only.
        if let app, page.host.isEmpty {
            switch Self.saveChoice(matches: Self.appSaveMatches(all, app: app), user: req.user, password: req.password) {
            case .new: startNew(req)
            case .fillUser: saveNew(req)
            case .done: endSave()
            case .confirm(let t): saveTarget = t; saveStep = .confirm
            case .pick(let list): saveCandidates = list; saveTarget = list.first; saveStep = .pick
            }
            return
        }
        var remembered: AFItem?
        if let g = GeneratedLedger.recall(page: page, password: req.password) {
            remembered = all.first(where: { $0.id == g.id && $0.vaultId == g.vault })
                ?? AFItem(id: g.id, title: "", user: "", password: req.password, urls: [], vaultId: g.vault, hasCode: false)
        }
        switch Self.saveChoice(matches: scored.map { $0.item }, user: req.user, password: req.password, remembered: remembered) {
        case .new: startNew(req)
        case .done: endSave()
        case .fillUser(let t): fillUser(t, req: req)
        case .confirm(let t): saveTarget = t; saveStep = .confirm
        case .pick(let list): saveCandidates = list; saveTarget = list.first; saveStep = .pick
        }
    }

    /// The logins linked to the app (`AppLinks.isLinked`), by title.
    nonisolated static func appSaveMatches(_ items: [AFItem], app: AppPage) -> [AFItem] {
        items.filter { $0.type == "login" && $0.apps.contains(app.id) }
            .sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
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

    /// PI-09l's button: on to the question for the ticked login.
    func confirmPick() { if saveTarget != nil { saveStep = .confirm } }

    /// PI-S09 Update: the new password goes into that login through the merged save; the old one stays as the previous revision.
    func updateSaved() async {
        guard let req = saveRequest, let target = saveTarget, let s = openSession, !saving else { return }
        saving = true
        let password = req.password
        let pg = page
        let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
            Result { try Self.writePassword(s, target: target, password: password, website: pg) }
        }.value
        saving = false
        switch result {
        case .success:
            s.lock(); openSession = nil
            markSaved()
            savedEntry = AFItem(id: target.id, title: target.title, user: target.user, password: "", urls: target.urls, vaultId: target.vaultId, hasCode: false)
            saveStep = .saved
        case .failure(let e): failSave(e)
        }
    }

    /// PI-S09b Done, and every save that needs no question: lock, then end the request as saved.
    func endSave() {
        openSession?.lock(); openSession = nil
        markSaved()
        completeSave?()
    }

    /// 130: a duplicate request for this sign-up completes without UI.
    private func markSaved() {
        if let r = saveRequest { SaveMarker.mark(origin: r.origin, password: r.password) }
    }

    /// A login was just written (new, or the user name added): the person sees "Saved" with the entry, and the sheet closes by
    /// itself (AFSaveBody.saved). A request that must not ask (generated password filled) ends at once.
    private func finishSaved(title: String? = nil, user: String? = nil) {
        guard saveRequest?.interactive == true else { endSave(); return }
        openSession?.lock(); openSession = nil
        markSaved()
        let h = saveForm
        let name = title ?? (h?.savedTitle.isEmpty == false ? h?.savedTitle : nil) ?? saveRequest?.title
            ?? (Site.registrableDomain(page.host) ?? page.host)
        savedEntry = AFItem(id: "saved", title: name.isEmpty ? String(localized: "Login") : name,
                            user: user ?? h?.savedUser ?? saveRequest?.user ?? "", password: "", urls: [], hasCode: false)
        saveStep = .saved
        phase = .ready
    }

    /// The saved generated login gets the submitted user name (and the page's website when it has none); the password stays.
    private func fillUser(_ target: AFItem, req: AFSaveRequest) {
        guard let s = openSession else { return }
        phase = .loading
        let pg = page
        Task {
            // The remembered login was deleted or trashed meanwhile: the sign-up is saved as a new login instead.
            let result: Result<Bool, Error> = await Task.detached(priority: .userInitiated) {
                Result {
                    guard try PasskeyModel.rows(s).contains(where: { $0.vault == target.vaultId && $0.id == target.id }) else { return false }
                    try Self.writePassword(s, target: target, password: nil, website: pg, username: req.user)
                    return true
                }
            }.value
            switch result {
            case .success(false):
                GeneratedLedger.forget(page: pg, password: req.password)
                saveNew(req)
            case .success(true):
                GeneratedLedger.forget(page: pg, password: req.password)
                await PasskeyIdentities.sync(session: s)
                finishSaved(title: target.title, user: req.user.isEmpty ? target.user : req.user)
            case .failure(let e): failSave(e)
            }
        }
    }

    /// 106: a new login opens the whole item form, prefilled, in the vault last saved to; Save there writes it. A request that
    /// must not ask (generated password filled) is written at once.
    private func startNew(_ req: AFSaveRequest) {
        guard req.interactive else { saveNew(req); return }
        guard let s = openSession else { return }
        phase = .loading
        let pg = page, app = pg.host.isEmpty ? app : nil
        Task {
            let listed: Result<[VaultInfo], Error> = await Task.detached(priority: .userInitiated) {
                Result { LastSaveVault.writable(try Decode.vaults(try s.listVaults())) }
            }.value
            switch listed {
            case .failure(let e): failSave(e)
            case .success(let vaults):
                guard !vaults.isEmpty else {
                    failSave(PassFfiError.Failed(message: String(localized: "No vault of your own to save the login in.")))
                    return
                }
                let vault = LastSaveVault.pick(vaults, remembered: LastSaveVault.recall())
                saveForm = AFEditorHost(session: s, vaults: vaults, selected: vault, onSaved: { [weak self] in self?.finishSaved() })
                saveDraft = AFSaveDraft.draft(req: req, page: pg, app: app, vaultId: vault, now: Int64(Date().timeIntervalSince1970 * 1000))
                saveStep = .form
                phase = .ready
            }
        }
    }

    private func saveNew(_ req: AFSaveRequest) {
        guard let s = openSession else { return }
        phase = .loading
        let pg = page, app = pg.host.isEmpty ? app : nil
        Task {
            let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
                Result { try Self.writeNew(s, req: req, page: pg, app: app) }
            }.value
            switch result {
            case .success:
                await PasskeyIdentities.sync(session: s)   // QuickType offers the new login
                finishSaved()
            case .failure(let e): failSave(e)
            }
        }
    }

    /// "Suggest strong password" (a page with no login): the generated password is saved as a new login with the page's website
    /// first, and only then filled, so it is never lost. A failed save fills nothing.
    @Published var showGenerator = false
    @Published var savingGenerated = false
    func useFreshPassword() {
        guard let p = try? generatePassword(spec: CredentialProviderViewController.generatorSpec(rules: nil, symbols: true)) else { return }
        useGenerated(p)
    }
    func useGenerated(_ password: String) {
        guard !finishing, !savingGenerated, let s = openSession else { return }
        savingGenerated = true
        let req = Self.generatedRequest(password), pg = page
        Task {
            let result: Result<Void, Error> = await Task.detached(priority: .userInitiated) {
                Result { try Self.writeNew(s, req: req, page: pg, generated: true) }
            }.value
            savingGenerated = false
            switch result {
            case .success:
                await PasskeyIdentities.sync(session: s)
                finishing = true
                s.lock(); openSession = nil
                pick("", password)
            case .failure(let e):
                s.lock(); openSession = nil
                phase = .error(AppModelMessage.text(e))
            }
        }
    }

    /// The save a generated password makes: no user name yet, titled after the site.
    nonisolated static func generatedRequest(_ password: String) -> AFSaveRequest { AFSaveRequest(user: "", password: password, title: nil) }

    private func failSave(_ e: Error) {
        openSession?.lock(); openSession = nil
        saveFailed = true
        phase = .error(AppModelMessage.text(e))
    }

    /// Sets the login's password (nil: leave it) and appends `website`'s saved form to its urls when it has no website
    /// for that host. Both go through one merged save.
    nonisolated private static func writePassword(_ s: PassSession, target: AFItem, password: String?, website: SitePage?, username: String? = nil) throws {
        guard var r = try PasskeyModel.rows(s).first(where: { $0.vault == target.vaultId && $0.id == target.id }) else {
            throw PassFfiError.Failed(message: String(localized: "This login is no longer in your vault."))
        }
        var fields = r.item["fields"] as? [[String: Any]] ?? []
        if let website, !website.host.isEmpty {
            let urls = r.item["urls"] as? [String] ?? []
            let added = website.addingHost(to: urls)
            if added != urls { r.item["urls"] = added }
        }
        // The item's own password field (any client's name for it: CredentialFields), its name and id kept.
        if let password, let i = CredentialFields.passwordIndex(names: fields.map { $0["name"] as? String ?? "" },
                                                  kinds: fields.map { $0["kind"] as? String ?? "" },
                                                  type: r.item["type"] as? String ?? "login") {
            fields[i]["value"] = password
        } else if let password { fields.append(["id": newId(), "name": "password", "kind": "hidden", "value": password]) }
        if let username {
            if let i = CredentialFields.userIndex(names: fields.map { $0["name"] as? String ?? "" }, kinds: fields.map { $0["kind"] as? String ?? "" }) { fields[i]["value"] = username }
            else { fields.append(["id": newId(), "name": "username", "kind": "text", "value": username]) }
        }
        r.item["fields"] = fields
        r.item["updated"] = Int64(Date().timeIntervalSince1970 * 1000)
        guard let j = PasskeyModel.json(r.item) else { throw PassFfiError.Failed(message: String(localized: "Something went wrong.")) }
        _ = try s.saveItemMerged(vaultId: r.vault, itemId: r.id, itemJson: j)
    }

    /// Title: the request's own, else the registrable domain. Website: the page (host and path; scheme and port too when
    /// they are not https on 443, so a plain-http LAN login stays exact for its page). No page (an untrusted identifier): none.
    @discardableResult
    nonisolated private static func writeNew(_ s: PassSession, req: AFSaveRequest, page: SitePage, generated: Bool = false, app: AppPage? = nil) throws -> (vault: String, id: String) {
        guard let vault = try Decode.ownedVault(try s.listVaults()) else {
            throw PassFfiError.Failed(message: String(localized: "No vault of your own to save the login in."))
        }
        // The list the sheet read can be stale or miss a login: read the vault itself once more. A login on this site with the
        // same user name (or the only one, when the request has none) takes the password: never a second login for it.
        if !generated, !page.host.isEmpty || app != nil, let rows = try? PasskeyModel.rows(s) {
            let cands: [(vault: String, id: String, user: String)] = rows.compactMap { r in
                guard PassItem.appType(raw: r.item) == "login" else { return nil }
                if let app {
                    let linked = (r.item["apps"] as? [[String: Any]] ?? []).compactMap { e in
                        (e["id"] as? String).map { LinkedApp(id: $0, name: "", added: 0) } }
                    guard AppLinks.isLinked(linked, appId: app.id) else { return nil }
                } else {
                    guard (r.item["urls"] as? [String] ?? []).contains(where: { Site.match(saved: $0, page: page) != nil }) else { return nil }
                }
                let fields = r.item["fields"] as? [[String: Any]] ?? []
                let names = fields.map { $0["name"] as? String ?? "" }, kinds = fields.map { $0["kind"] as? String ?? "" }
                let user = CredentialFields.userIndex(names: names, kinds: kinds).flatMap { fields[$0]["value"] as? String } ?? ""
                return (r.vault, r.id, user)
            }
            if let i = sameSiteLogin(users: cands.map { $0.user }, requestUser: req.user) {
                let t = AFItem(id: cands[i].id, title: "", user: cands[i].user, password: "", urls: [], vaultId: cands[i].vault, hasCode: false)
                try writePassword(s, target: t, password: req.password, website: page)
                return (t.vaultId, t.id)
            }
        }
        let item = newLoginItem(req: req, page: page, app: app, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard let j = PasskeyModel.json(item) else { throw PassFfiError.Failed(message: String(localized: "Something went wrong.")) }
        let id = newId()
        _ = try s.saveItemMerged(vaultId: vault.id, itemId: id, itemJson: j)
        // A password Pass generated is remembered for this origin: a later write of it updates this login.
        if generated { GeneratedLedger.remember(page: page, password: req.password, vault: vault.id, id: id) }
        return (vault.id, id)
    }

    /// Which of the site's logins (by user name) a save request updates: the one with the request's user name (case-insensitive);
    /// with no user name in the request, the only login. Otherwise nil (a new login, or the caller asks).
    nonisolated static func sameSiteLogin(users: [String], requestUser: String) -> Int? {
        if requestUser.isEmpty { return users.count == 1 ? 0 : nil }
        return users.firstIndex { $0.caseInsensitiveCompare(requestUser) == .orderedSame }
    }

    /// `app`: a login saved from an app with no website: its App ID goes into `apps` (never `urls`); the title is the request's,
    /// else the app's name, else "Login".
    nonisolated static func newLoginItem(req: AFSaveRequest, page: SitePage, app: AppPage? = nil, now: Int64) -> [String: Any] {
        let site = Site.registrableDomain(page.host) ?? page.host
        let fallback = site.isEmpty ? (app.map { $0.name.isEmpty ? String(localized: "Login") : $0.name } ?? String(localized: "Login")) : site
        let raw: [String: Any] = [
            "v": 2, "type": "login", "title": req.title ?? fallback,
            "fields": [["id": newId(), "name": "username", "kind": "text", "value": req.user],
                       ["id": newId(), "name": "password", "kind": "hidden", "value": req.password]],
            "sections": [], "urls": page.host.isEmpty ? [] : [page.savedWebsite], "notes": "", "tags": [], "favorite": false,
            "pinned": false, "passkeys": [], "attachments": [], "created": now, "updated": now,
        ]
        if let app, page.host.isEmpty { return AppLinks.linked(raw, app: app, now: now) }
        return raw
    }

    #if DEBUG
    /// Preview leg `PI-S09-save`: opens the offline vault the driver made, then runs the save request for real.
    func debugOpenLocal(password: String) async { await openLocalDebug(password: password) }
    #endif

    /// Cancel: lock, then end the request.
    func close() {
        dropUnlocked()
        cancel()
    }

    /// F6: locks the open session and lets go of every login read from it (an error, a dismissed sheet, Cancel).
    /// Idempotent; a pick that already handed its session to `finish` is not touched.
    func dropUnlocked() {
        unlockGuard.drop()
        openSession?.lock(); openSession = nil
        if !all.isEmpty { all = [] }
        if !usages.isEmpty { usages = [] }
        saveCandidates = []; saveTarget = nil; saveForm = nil; saveDraft = nil
        fillTotp = nil; addSitePrompt = nil
        textItem = nil; textOptions = []
    }

    // MARK: unlock

    func start() async {
        saveFailed = false; itemError = false
        if isLocal { await startLocal(); return }
        if isLinked { await unlockLinked(); return }
        if !signedIn { phase = .error(String(localized: "Open Pass and sign in first.")); return }
        if hasFaceId { await unlockWithFaceId() } else { noSecret = true; phase = .handOver }
    }

    private var unlockGuard = UnlockGuard()

    func unlockWithFaceId() async {
        guard unlockGuard.enter() else { return }   // a tap just before the automatic prompt: one keychain read at a time
        defer { unlockGuard.leave() }
        if isLocal { await unlockLocalWithFaceId(); return }
        if isLinked { await unlockLinked(); return }
        guard let sealedBio = store.sealedBio, let sealedSession = store.sealedSession else { noSecret = true; phase = .handOver; return }
        phase = .locked; faceIdFailed = false
        var secret: Data
        do { secret = try await store.faceIdSecret(reason: unlockReason) }
        catch { faceIdFailed = true; return }
        defer { secret.resetBytes(in: 0..<secret.count) }
        faceIdMatchedAt = Date()
        await open(sealed: sealedBio, secret: secret, slot: .bio, sealedSession: sealedSession)
    }

    /// Linked mode: one secret read (Face ID, the system offers the passcode), same `open` path as Face ID.
    private func unlockLinked() async {
        guard let sealed = store.sealedLinked, let sealedSession = store.sealedSession else { markLinkedGone(); return }
        phase = .locked; faceIdFailed = false; linkedGone = false
        switch await store.linkedSecret(reason: unlockReason) {
        case .secret(var secret):
            defer { secret.resetBytes(in: 0..<secret.count) }
            await open(sealed: sealed, secret: secret, slot: .linked, sealedSession: sealedSession)
        case .cancelled, .failed: faceIdFailed = true
        case .gone: markLinkedGone()
        }
    }

    private func markLinkedGone() {
        linkedGone = true
        phase = .error(String(localized: "Pass couldn't read the vault on this iPhone, so nothing was filled. Open Pass to check it, then try again."))
    }

    // MARK: offline vault (no network, no account)

    private func startLocal() async {
        await unlockLocalWithFaceId()
    }

    /// 89: whether the offline vault's Face ID / passcode secret exists, asked WITHOUT any prompt (the context may not
    /// interact: an existing item answers "interaction not allowed", a missing one "not found"). Same service and account
    /// as KeyStore's `localBioAccount`; any other answer counts as present so the normal read decides.
    private static func localSecretExists() -> Bool {
        let ctx = LAContext()
        ctx.interactionNotAllowed = true
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                kSecAttrService as String: "io.beebeeb.pass.vault",
                                kSecAttrAccount as String: "local-bio-secret",
                                kSecUseDataProtectionKeychain as String: true,
                                kSecUseAuthenticationContext as String: ctx,
                                kSecMatchLimit as String: kSecMatchLimitOne]
        return SecItemCopyMatching(q as CFDictionary, nil) != errSecItemNotFound
    }

    private func unlockLocalWithFaceId() async {
        // 89: Face ID / passcode unlock never turned on: say so at once. Asking the system to evaluate first left the sheet
        // waiting on a prompt that has nothing to unlock (no Face ID enrolled, no passcode on the simulator).
        guard Self.localSecretExists() else { localFaceIdGone = true; noSecret = true; phase = .handOver; return }
        phase = .locked; faceIdFailed = false
        switch await store.localFaceIdSecretResult(reason: unlockReason) {
        case .secret(var secret):
            defer { secret.resetBytes(in: 0..<secret.count) }
            await openLocal(secret: secret)
        case .cancelled, .failed:
            faceIdFailed = true
        case .unavailable:
            localFaceIdGone = true; noSecret = true; phase = .handOver
        }
    }

    #if DEBUG
    /// Preview leg only (compiled out of release builds, so never in the shipped extension): the offline vault opened
    /// with the password the driver made it with.
    private func openLocalDebug(password: String) async {
        let f = fetch, keep = keep
        let since = unlockGuard.begin()
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            var opened: PassSession?
            do {
                let s = try PassSession.localOpenPassword(storage: GroupStorage.shared, fetch: f, password: password)
                opened = s
                return .success(Loaded(items: try Self.logins(s, keep: keep, cached: false).items, usages: try Self.loadUsages(s), session: s))
            } catch { opened?.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { phase = .locked; return }
            load(l)
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
    }
    #endif

    private func openLocal(secret: Data) async {
        let f = fetch, keep = keep
        let since = unlockGuard.begin()
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            var opened: PassSession?
            do {
                let s = try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f,
                                                        credential: Self.localFaceCredential, secret: secret)
                opened = s
                return .success(Loaded(items: try Self.logins(s, keep: keep, cached: false).items, usages: try Self.loadUsages(s), session: s))
            } catch { opened?.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { phase = .locked; return }
            load(l)
        case .failure:
            localFaceIdGone = true; phase = .handOver   // the secret no longer opens the vault: the app unlocks it
        }
    }

    /// "Use a password instead" from the passkey sheet (PI-09i): the vault that sheet opened is read here as an unlock
    /// would (`cached`: an account's sealed copies, then the changes after them), and this sheet owns it from now on.
    func adopt(_ s: PassSession?, cached: Bool) async {
        guard let s else { await start(); return }
        let keep = keep
        let since = unlockGuard.begin()
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            do {
                let l = try Self.logins(s, keep: keep, cached: cached)
                return .success(Loaded(items: l.items, usages: try Self.loadUsages(s), session: s, since: l.since, cached: cached))
            } catch { s.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { phase = .locked; return }
            load(l)
            if cached { Task { await applyChanges(l.since, session: l.session, keep: keep) } }
        case .failure(let e): phase = .error(AppModelMessage.text(e))
        }
    }

    /// Set when Face ID matched; `load` logs the milliseconds to the ready list (the launch measurement, nothing else is logged).
    private var faceIdMatchedAt: Date?
    static let textLog = Logger(subsystem: "io.beebeeb.pass.autofill", category: "text-insert")
    private static let timing = Logger(subsystem: "io.beebeeb.pass.timing", category: "autofill-faceid")

    private func load(_ l: Loaded) {
        all = l.items; usages = l.usages; rebuildIfStale(); openSession = l.session; readsCache = l.cached; refreshed = []
        phase = .ready
        if let t = faceIdMatchedAt { faceIdMatchedAt = nil; 
            #if DEBUG
            Self.timing.notice("faceid_to_rows_ms=\(Int(Date().timeIntervalSince(t) * 1000)) items=\(l.items.count)")
            #endif
        }
        if mode == .save, let req = saveRequest { resolveSave(req) } else { fillWanted() }
    }

    /// A QuickType pick fills the login its record names at once (in code mode: its current one-time code). A missing
    /// record (trashed, deleted or in a vault that was left since the identities were written) leaves the list, and the
    /// identities are rewritten from the vault that was just read, so QuickType stops offering it.
    private func fillWanted() {
        guard let w = wantedRecord else { fillSoleBestMatch(); return }
        wantedRecord = nil
        if let r = all.first(where: { "\($0.vaultId)/\($0.id)" == w }), mode != .codes || codeState(r, now: .now) != nil {
            if mode == .codes { chooseCode(r) } else { choose(r) }
        } else if let s = openSession {
            Task { await PasskeyIdentities.sync(session: s) }
        }
    }

    /// One Face ID in total: the unlock was the only confirmation, so a list with exactly one Best Match for this site
    /// (nothing else used here, no passkey row, not "Use a password instead") fills it without a tap. Any other list stays.
    private func fillSoleBestMatch() {
        guard let r = Self.soleBestMatch(mode: mode, hidePasskeyRow: hidePasskeyRow, host: host,
                                         passkeysHere: !passkeysHere.isEmpty, ranked: ranked, byId: byId, app: app != nil) else { return }
        choose(r)
    }

    /// The gate of the fill without a tap: passwords mode, not "Use a password instead", a trusted page (an untrusted
    /// identifier has no host) or an app whose App ID a login is linked to (`app`), no passkey for it, exactly one Best
    /// match (same origin: F2) and nothing else used here.
    nonisolated static func soleBestMatch(mode: Mode, hidePasskeyRow: Bool, host: String, passkeysHere: Bool,
                                          ranked rk: RankedSections, byId: [String: AFItem], app: Bool = false) -> AFItem? {
        guard mode == .passwords, !hidePasskeyRow, !host.isEmpty || app, !passkeysHere else { return nil }
        guard rk.best.count == 1, rk.recent.isEmpty else { return nil }
        return byId[rk.best[0].id]
    }

    /// `since`: per vault, the revision of the cached list the items came from (`ItemCache`); the changes after it are pulled once the sheet shows.
    /// `cached`: the account's vaults, whose sealed copies (`ItemCache`) the pick reads; false for the offline vault.
    private struct Loaded: @unchecked Sendable {
        var items: [AFItem]; var usages: [LoginUsage]; var session: PassSession; var since: [String: UInt64] = [:]; var cached = false
    }
    /// The open session's vaults have sealed copies the pick may read (`readLogin`).
    private var readsCache = false
    /// "<vaultId>/<itemId>" of the logins the changes after the copy touched: the pick reads those fresh.
    private var refreshed: Set<String> = []

    nonisolated private static func loadUsages(_ s: PassSession) throws -> [LoginUsage] {
        try Decode.vaults(try s.listVaults()).map { LoginUsage.load(session: s, vaultId: $0.id) }
    }

    /// Every vault in the list is read fresh at each unlock; `Decode.items` drops trashed and deleted items, and a vault
    /// that was left or revoked is no longer listed, so none of those can show in the sheet.
    /// A vault with a sealed cache (`ItemCache`, written by the app) is read from it, no pull: `since` gets its revision.
    nonisolated private static func logins(_ s: PassSession, keep: AFKeep, cached: Bool = true) throws -> (items: [AFItem], since: [String: UInt64]) {
        var out: [AFItem] = []
        var since: [String: UInt64] = [:]
        for v in try Decode.vaults(try s.listVaults()) {
            // One vault's decoded items at a time: only the sheet's fields leave this scope.
            try autoreleasepool {
                if cached, let c = ItemCache.load(session: s, vaultId: v.id) {
                    out += afItems(c.items, keep: keep, sorted: false); since[v.id] = c.revision
                } else {
                    out += afItems(try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id), keep: keep, sorted: false)
                }
            }
        }
        out.sort { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        malloc_zone_pressure_relief(nil, 0)   // the decoded vaults are freed: hand their pages back to the system
        return (out, since)
    }

    /// The changes since the cached revisions, applied to the list on screen: a changed id leaves, its live form comes back.
    /// Quiet on any error (offline): the cached list stays, and the pick reads the login fresh.
    private func applyChanges(_ since: [String: UInt64], session s: PassSession, keep: AFKeep) async {
        guard !since.isEmpty else { return }
        let delta: [(vault: String, changed: Set<String>, live: [AFItem])] = await Task.detached(priority: .userInitiated) {
            var out: [(String, Set<String>, [AFItem])] = []
            for (vid, rev) in since {
                guard let json = try? s.pullItems(vaultId: vid, since: rev), let d = try? ItemCache.rows(json), !d.rows.isEmpty,
                      let live = try? Decode.items(json, vault: vid) else { continue }
                out.append((vid, Set(d.rows.map(\.id)), Self.afItems(live, keep: keep, sorted: false)))
            }
            return out
        }.value
        guard !delta.isEmpty, openSession === s else { return }
        for d in delta { for id in d.changed { refreshed.insert("\(d.vault)/\(id)") } }
        var list = all
        for d in delta { list.removeAll { $0.vaultId == d.vault && d.changed.contains($0.id) }; list += d.live }
        list.sort { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        all = list
    }

    /// The login-bearing items (`PassItem.isLoginBearing`) among the vault's items, by title (the order search shows),
    /// with the secrets `keep` names and no others.
    nonisolated static func afItems(_ rows: [VaultItem], keepTotp: Bool = false, sorted: Bool = true) -> [AFItem] {
        afItems(rows, keep: AFKeep(totp: keepTotp), sorted: sorted)
    }

    nonisolated static func afItems(_ rows: [VaultItem], keep: AFKeep, sorted: Bool = true) -> [AFItem] {
        let out = rows.filter { keep.allTypes || $0.item.isLoginBearing }.map { row -> AFItem in
            let totp = row.item.totp?.isEmpty == false ? row.item.totp : nil
            var wantPassword = keep.passwordsFor.map { pg in
                row.item.urls.contains { Site.match(saved: $0, page: pg) != nil }
            } ?? false
            if let appId = keep.passwordsForApp, row.item.apps.contains(where: { $0.id == appId }) { wantPassword = true }
            return AFItem(id: row.id, title: row.item.title, user: row.item.username ?? "",
                          password: wantPassword ? (row.item.password ?? "") : "", urls: row.item.urls, vaultId: row.vaultId,
                          totp: keep.totp ? totp : nil, hasCode: totp != nil,
                          passkeys: row.item.passkeys.map { AFPasskey(rpId: $0.rpId, userName: $0.userName) }, type: row.item.type,
                          apps: row.item.apps.map(\.id))
        }
        return sorted ? out.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending } : out
    }

    /// What this unlock keeps of the secrets: see `AFItem`.
    private var keep: AFKeep { AFKeep(totp: mode == .codes, allTypes: mode == .text, passwordsFor: mode == .save ? page : nil,
                                                          passwordsForApp: mode == .save && page.host.isEmpty ? app?.id : nil) }

    /// `secret`: the Face ID or linked secret, opened without Argon2id. A blob in the old (password) format does not open
    /// here (no fallback): the extension hands over to the app, which opens it with the password and reseals.
    private func open(sealed: Data, secret: Data, slot: KeyStore.SecretSlot = .bio, sealedSession: Data) async {
        let s = session, device = store.deviceId, keep = keep, ks = store
        let since = unlockGuard.begin()
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            do {
                try ks.unlockWithSecret(s, slot: slot, sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: device, passwordFallback: false)
                let l = try Self.logins(s, keep: keep)
                return .success(Loaded(items: l.items, usages: try Self.loadUsages(s), session: s, since: l.since, cached: true))
            } catch { s.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { phase = .locked; return }
            load(l)
            Task { await applyChanges(l.since, session: l.session, keep: keep) }
        case .failure(let e):
            if KeyStore.isWrongFormat(e) { phase = .handOver }
            else { phase = .error(AppModelMessage.text(e)) }
        }
    }
}

/// Lets the fill happen once, by whichever of the usage write and the 1 s timer finishes first.
private final class FillGate: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false
    func fire() -> Bool { lock.lock(); defer { lock.unlock() }; if done { return false }; done = true; return true }
}

/// A session that can be locked (`PassSession`; a fake in the tests).
nonisolated protocol Lockable { func lock() }
extension PassSession: Lockable {}

/// The sheet can be dismissed or cancelled while an unlock is still loading (after Face ID matched). `dropUnlocked()`
/// then runs before the session exists, so the session that finishes later must be locked, not assigned.
/// `begin()` marks the start of an unlock, `drop()` the dismissal, `keep(_:since:)` the finish. `enter()`/`leave()`
/// keep a second Face ID read from starting while one runs (a tap just before the automatic prompt).
nonisolated struct UnlockGuard {
    private var epoch = 0
    private var running = false
    mutating func begin() -> Int { epoch }
    mutating func drop() { epoch += 1 }
    /// true: assign the session. false: it was dropped meanwhile and is locked here.
    func keep<S: Lockable>(_ s: S, since: Int) -> Bool {
        if since == epoch { return true }
        s.lock(); return false
    }
    mutating func enter() -> Bool { if running { return false }; running = true; return true }
    mutating func leave() { running = false }
}

enum AppModelMessage {
    private static func raw(_ e: Error) -> String {
        switch e {
        case PassFfiError.Failed(let m): return m
        case FetchError.Network(let m): return m
        default: return "\(e)"
        }
    }

    /// Decided on the error itself, never on the translated text.
    static func isWrongPassword(_ e: Error) -> Bool {
        let raw = raw(e)
        return raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") || raw == "Wrong email or password."
    }

    static func text(_ e: Error) -> String {
        let raw = raw(e)
        if isWrongPassword(e) { return String(localized: "Wrong email or password.") }
        if raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return String(localized: "You're offline. Check your connection and try again.")
        }
        return raw.isEmpty ? String(localized: "Something went wrong.") : raw
    }
}

// MARK: shared sheet pieces (also used by Passkeys.swift)

/// Rounded icon tile; sized with the text, not a fixed point size.
/// A section header in the system's small style (the frames' small caps), not the large bold default.
struct AFHeader: View {
    @Environment(\.theme) private var t
    let text: LocalizedStringKey
    init(_ text: LocalizedStringKey) { self.text = text }
    var body: some View {
        Text(text).font(.footnote).foregroundStyle(t.textSecondary).textCase(.uppercase)
            .fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
    }
}

/// The "Search all ..." field the frames draw as a row: under the list while idle (a tap opens search), above the
/// results with the keyboard once searching. The sheet keeps its Cancel / Pass / host header either way.
struct AFSearchField: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t
    @FocusState private var focused: Bool
    let prompt: LocalizedStringKey
    let active: Bool

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(t.textSecondary).accessibilityHidden(true)
            if active {
                // PI-09e draws no clear button: the Search key on an empty field goes back to the suggestions.
                TextField(prompt, text: $m.query).focused($focused).submitLabel(.search)
                    .onSubmit { if m.query.isEmpty { m.searching = false } }
                    .accessibilityIdentifier("af-search")
            } else {
                Text(prompt).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .background(active ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))   // idle: the frames' muted field
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(active ? t.accent : t.cardBorder, lineWidth: active ? 1.5 : 1))
        .contentShape(Rectangle())
        .onTapGesture { if !active { m.searching = true } }
        .accessibilityElement(children: active ? .contain : .combine)   // idle: one button named by its prompt
        .accessibilityAddTraits(active ? [] : .isButton)
        .modifier(AFSearchRow(active: active))
        .task { if active { await Task.yield(); try? await Task.sleep(nanoseconds: 150_000_000); focused = true } }   // after the field is in the hierarchy: FocusState set in the build frame is dropped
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
/// The hand-over sheet's action: Cancel only. A credential provider has no supported way to open its app (114).
struct AFHandOverButtons: View {
    @Environment(\.theme) private var t
    let cancel: () -> Void
    let prefix: String
    var body: some View {
        VStack(spacing: 8) {
            Button(String(localized: "Cancel")) { cancel() }.font(.headline).foregroundStyle(t.textSecondary)
                .frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
                .accessibilityIdentifier("\(prefix)-hand-over-cancel")
        }
        .padding(.horizontal, 20).padding(.bottom, 8)
    }
}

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
        ScrollView {   // the message scrolls when large text does not fit the sheet
        VStack(spacing: 10) {
            AFTile(side: 56, radius: Radius.xl) {
                Image(systemName: symbol).font(.title2).foregroundStyle(danger ? Color.red : Color.primary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(danger ? Color.red.opacity(0.14) : Color.clear)
            }
            Text(title).font(.title2.weight(.semibold)).multilineTextAlignment(.center).padding(.top, 8)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier(titleId ?? "")
            Text(text).font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                .accessibilityIdentifier(textId ?? "")
            if offlineBadge {
                Label("Offline", systemImage: "icloud.slash").font(.footnote.weight(.semibold))
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(t.tile, in: Capsule()).padding(.top, 4)
            }
        }
        .padding(.horizontal, 28).padding(.top, 32)
        .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

// MARK: views (PI-09 .. PI-09f)

struct AutoFillSheet: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t

    var body: some View {
        NavigationStack {
            content
                .navigationTitle("Pass")
                .navigationSubtitle(m.app?.label ?? m.page.label)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    // PI-S09b has no Cancel: the password is saved, Done ends the request.
                    // The item form (106) has its own Cancel and Save.
                    if !(m.mode == .save && m.phase == .ready && (m.saveStep == .done || m.saveStep == .form || m.saveStep == .saved)) {
                        ToolbarItem(placement: .cancellationAction) {
                            // PI-S08: Cancel is ink, not the amber tint (amber on the bar fails contrast).
                            Button("Cancel") { m.close() }.tint(t.text).accessibilityIdentifier("af-cancel")
                        }
                    }
                }
        }
    }

    @ViewBuilder private var content: some View {
        switch m.phase {
        case .locked, .loading: locked
        case .handOver: handOver
        case .ready:
            switch m.mode {
            case .codes: codes
            case .text: textInsert
            case .save: AFSaveBody()
            case .passwords: list
            }
        case .error(let msg): errorView(msg)
        }
    }

    // PI-09: locked
    private var locked: some View {
        AFMessage(symbol: "lock", title: m.isLocal ? String(localized: "Unlock Pass") : String(localized: "Pass is locked"),
                  text: m.mode == .save
                      ? String(localized: "Unlock to save the password for this site in Pass.")
                      : m.mode == .text
                      ? String(localized: "Unlock to pick an item and a field to insert. Nothing is inserted until you tap a field.")
                      : m.mode == .codes
                      ? String(localized: "Unlock to see the one-time codes saved for this site. Nothing is filled until you pick one.")
                      : m.isLocal
                      ? String(localized: "Use Face ID, or open Pass to unlock it. Nothing is filled until you pick a login.")
                      : String(localized: "Unlock to see the logins saved for this site. Nothing is filled until you pick one."),
                  titleId: "af-locked", offlineBadge: m.isLocal)
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    PrimaryButton(title: m.isLocal ? String(localized: "Use Face ID") : String(localized: "Unlock with Face ID"), systemImage: "faceid",
                                  busy: m.phase == .loading, id: "af-face-id") {
                        Task { await m.unlockWithFaceId() }
                    }
                }
                .padding(.horizontal, 20).padding(.bottom, 8)
            }
    }

    /// The extension never asks for the password (it would run Argon2id, 256 MiB, in an extension): the app unlocks the vault.
    /// 73: with no secret at all (Face ID never turned on) the sheet says so and opens Pass; a secret that exists but
    /// cannot open here (an old-format seal) asks for one unlock in Pass.
    private var handOver: some View {
        AFMessage(symbol: "lock",
                  title: m.noSecret || m.isLocal ? String(localized: "Turn on Face ID in Pass") : String(localized: "Open Pass to unlock"),
                  text: m.noSecret
                    ? String(localized: "Turn on Face ID or passcode unlock in Pass to use AutoFill: open Pass, go to Settings, and switch on Unlock with Face ID. Nothing is filled until you pick a login.")
                    : m.isLocal
                    ? String(localized: "Turn on Face ID in Pass to use AutoFill. Open Pass, go to Settings, and switch on Unlock with Face ID. Nothing is filled until you pick a login.")
                    : String(localized: "Open Pass and unlock it once. Then Face ID works here. Nothing is filled until you pick a login."),
                  titleId: "af-hand-over", textId: "af-hand-over-text")
            .safeAreaInset(edge: .bottom) {
                AFHandOverButtons(cancel: { m.close() }, prefix: "af")
            }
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
                    if let app = m.app { Text("Picking one fills it into \(app.label). Search runs on this iPhone.") }
                    else if m.host.isEmpty { Text("Picking one fills it into this site. Search runs on this iPhone.") }
                    else { Text("Picking one fills it into \(m.host). Search runs on this iPhone.") }
                }
            } else {
                #if DEBUG
                if !m.debugNote.isEmpty {   // driver T06 only: the identity store read-back (counts)
                    Section { Text(m.debugNote).font(.caption.monospaced()).accessibilityIdentifier("af-debug-note") }
                }
                #endif
                let rk = m.ranked
                let byId = m.byId
                let pks = m.passkeysHere
                if !pks.isEmpty {
                    Section {
                        ForEach(Array(pks.enumerated()), id: \.offset) { _, p in
                            HStack(spacing: 12) {
                                AFTile(side: 34) { Image(systemName: "person.badge.key").font(.subheadline) }
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("Passkey available").font(.callout.weight(.medium))
                                    Text(p.passkey.userName.isEmpty ? p.item.title : "\(p.item.title) \u{00B7} \(p.passkey.userName)")
                                        .font(.caption.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1)
                                    Text(p.passkey.rpId).font(.caption.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1)
                                    Text("Choose passkey sign-in on the site.").font(.caption).foregroundStyle(t.textSecondary)
                                }
                                Spacer(minLength: 0)
                            }
                            .accessibilityElement(children: .combine).accessibilityIdentifier("af-passkey-available")
                        }
                        .listRowBackground(t.card)
                    } header: { AFHeader("Passkey") }
                }
                if rk.best.isEmpty && !m.host.isEmpty {
                    Section {
                        // One tap: a fresh strong password is saved and filled. The sheet is only for changing its options.
                        Button { m.useFreshPassword() } label: {
                            Label("Suggest strong password", systemImage: "wand.and.stars").font(.body.weight(.medium))
                        }
                        .disabled(m.savingGenerated).accessibilityIdentifier("af-suggest-password")
                        Button { m.showGenerator = true } label: {
                            Label("Change options…", systemImage: "slider.horizontal.3").font(.body)
                        }
                        .disabled(m.savingGenerated).accessibilityIdentifier("af-generator-options")
                    } footer: { Text("Saved to Pass as a new login for \(m.host) before it is filled.") }
                }
                if let app = m.app, rk.best.isEmpty && pks.isEmpty {
                    // PI-09d in an app: nothing linked to it yet; a pick from search links it.
                    Section {
                        VStack(spacing: 8) {
                            AFTile(side: 52, radius: Radius.xl) { Image(systemName: "magnifyingglass").font(.title3) }
                            Text("No login for \(app.label)").font(.title3.weight(.semibold)).multilineTextAlignment(.center)
                                .accessibilityIdentifier("af-empty")
                            Text("Pass can't save a new login from here. Add it in the Pass app, then come back.")
                                .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        }
                        .frame(maxWidth: .infinity).padding(.vertical, 12)
                    }
                } else if rk.best.isEmpty && rk.recent.isEmpty && rk.other.isEmpty && pks.isEmpty {
                    Section {
                        VStack(spacing: 8) {
                            AFTile(side: 52, radius: Radius.xl) { Image(systemName: "magnifyingglass").font(.title3) }
                            Text("Nothing saved for this site").font(.title3.weight(.semibold)).multilineTextAlignment(.center)
                                .accessibilityIdentifier("af-empty")
                            Group {
                                if m.host.isEmpty { Text("Pass has no login for this site. You can still pick one from your vault.") }
                                else { Text("Pass has no login for \(m.host). You can still pick one from your vault.") }
                            }
                            .font(.subheadline).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                        }
                        .frame(maxWidth: .infinity).padding(.vertical, 12)
                    }
                } else {
                    rankedSection("Best match", rk.best, byId, showUsed: false, showMatch: true)
                    rankedSection("Recently used here", rk.recent, byId, showUsed: true)
                    rankedSection("Other logins for \(rk.site)", rk.other, byId, showUsed: false)
                }
                // PI-S08: the search field sits under the list, the footer line under it.
                Section { AFSearchField(prompt: "Search all logins", active: false) } footer: {
                    Label {
                        if let app = m.app { Text("Unlocked with Face ID. Pass only sees \(app.label).") }
                        else { Text("Unlocked with Face ID. Pass only sees this site.") }
                    } icon: { Image(systemName: "checkmark").foregroundStyle(t.green).accessibilityHidden(true) }.font(.footnote).foregroundStyle(t.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .listStyle(.insetGrouped)
        }
        .background(t.bg)   // PI-09e: one sheet colour behind the search field and the list
        .overlay {
            if let site = m.addedSite {
                VStack(spacing: 10) {
                    Image(systemName: "checkmark.circle.fill").font(.system(size: 44)).foregroundStyle(t.green).accessibilityHidden(true)
                    Text("Added \(site)").font(.subheadline.weight(.medium)).foregroundStyle(t.text)
                }
                .padding(24).background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
                .accessibilityElement(children: .combine).accessibilityIdentifier("af-site-added")
                .transition(.opacity)
            }
        }
        .animation(.default, value: m.addedSite)
        .alert("Couldn't add the website", isPresented: Binding(get: { m.addSiteFailed != nil }, set: { _ in }), presenting: m.addSiteFailed) { p in
            Button("Fill anyway") { m.fillAfterAddSite(p) }
        } message: { _ in Text("The website was not added to this login. It will still be filled.") }
        .textInputAutocapitalization(.never).autocorrectionDisabled()
        .sheet(isPresented: $m.showGenerator) { GeneratorSheet { m.useGenerated($0) } }
    }

    @ViewBuilder private func rankedSection(_ title: LocalizedStringKey, _ rows: [RankedRow], _ byId: [String: AFItem],
                                            showUsed: Bool, showMatch: Bool = false) -> some View {
        let items = rows.compactMap { r in byId[r.id].map { ($0, r) } }
        if !items.isEmpty {
            Section {
                ForEach(items, id: \.0.id) { item, r in
                    row(item, used: showUsed ? r.lastUsed.map { LoginRank.usedLabel($0, now: .now) } : nil, chip: r.chipHost,
                        match: showMatch ? matchLine(item) : nil)
                }
            } header: { AFHeader(title) }
        }
    }

    /// Best match: the saved website that matched the page (host and path, no scheme) and when the login was last used,
    /// on any website, from the uses core keeps for the vault ("Never used" when none).
    private func matchLine(_ r: AFItem) -> String {
        if let app = m.app {   // an app: its name and the last use of the login anywhere
            let last = m.usages.first { $0.vaultId == r.vaultId }?.lastUsed(itemId: r.id)
            return "\(app.label) \u{00B7} \(last.map { LoginRank.usedLabel($0, now: .now) } ?? String(localized: "Never used"))"
        }
        let page = m.page
        var best: (tier: MatchTier, depth: Int, url: String)?
        for u in r.urls {
            guard let t = Site.tier(saved: u, page: page) else { continue }
            if let b = best, (b.tier, -b.depth) <= (t.tier, -t.depth) { continue }
            best = (t.tier, t.depth, u)
        }
        var shown = (best?.url ?? r.urls.first ?? page.host).trimmingCharacters(in: .whitespaces)
        if let i = shown.range(of: "://") { shown = String(shown[i.upperBound...]) }
        if shown.hasPrefix("www.") { shown.removeFirst(4) }
        while shown.hasSuffix("/") { shown.removeLast() }
        let usage = m.usages.first { $0.vaultId == r.vaultId }
        let last = usage?.lastUsed(itemId: r.id)
        let used = last.map { LoginRank.usedLabel($0, now: .now) } ?? String(localized: "Never used")
        return "\(shown) \u{00B7} \(used)"
    }

    private func row(_ r: AFItem, used: String? = nil, chip: String? = nil, match: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { m.choose(r) } label: { AFLoginRow(item: r, used: used, chip: chip, match: match) }
                .buttonStyle(.plain).accessibilityIdentifier("af-row-\(r.title)")
            // A login that does not match the page fills at once; the site can be added once, here.
            if m.mode == .passwords, m.app == nil, !m.host.isEmpty, Site.needsWebsite(urls: r.urls, page: m.page) {
                Button { m.choose(r, addSite: true) } label: {
                    Label("Add \(m.hostLabel) to this login", systemImage: "plus.circle").font(.caption.weight(.medium))
                }
                .buttonStyle(.borderless).tint(t.text).padding(.leading, 46)
                .accessibilityIdentifier("af-add-site-\(r.title)")
            }
        }
        .listRowBackground(t.card)   // PI-S08: a half-height sheet greys the system row fill
    }

    // Text insertion: every item, then the fields of the one picked. Nothing is inserted until a field is tapped.
    @ViewBuilder private var textInsert: some View {
        if let item = m.textItem { textFields(item) } else { textItems }
    }

    private var textItems: some View {
        VStack(spacing: 0) {
            AFSearchField(prompt: "Search all items", active: true)
            List {
                let r = m.searchResults
                if r.isEmpty {
                    Section { Text("Nothing in your vault matches.").foregroundStyle(t.textSecondary).accessibilityIdentifier("af-text-empty") }
                } else {
                    Section {
                        ForEach(r) { item in
                            Button { m.chooseForText(item) } label: {
                                AFLoginRow(item: item, used: nil, chip: nil, match: nil, site: AutoFillModel.siteLine(item.urls), badge: item.hasCode ? String(localized: "2FA") : nil)
                            }
                            .buttonStyle(.plain).accessibilityIdentifier("af-row-\(item.title)")
                            .listRowBackground(t.card)
                        }
                    } header: { AFHeader("\(r.count) items") } footer: {
                        Text("Pick an item, then the field to insert. Search runs on this iPhone.")
                    }
                }
            }
            .listStyle(.insetGrouped)
        }
        .background(t.bg)
        .textInputAutocapitalization(.never).autocorrectionDisabled()
    }

    private func textFields(_ item: AFItem) -> some View {
        List {
            Section {
                if m.textOptions.isEmpty {
                    Text("This item has nothing to insert.").foregroundStyle(t.textSecondary)
                }
                ForEach(m.textOptions) { o in AFFieldRow(option: o) }
            } header: { AFHeader("\(item.title)") } footer: {
                Text("Tap a field to insert it where you were typing. The copy icon copies it for 60 seconds, on this iPhone only.")
            }
            Section {
                Button("Choose another item") { m.backToItems() }.accessibilityIdentifier("af-text-back")
            }
        }
        .listStyle(.insetGrouped)
        .background(t.bg)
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
                            Text("No one-time codes for this site").font(.title3.weight(.semibold)).multilineTextAlignment(.center)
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
                } footer: { Text("Tap a code to fill it. Codes change every 30 seconds.").font(.footnote).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true) }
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
                        // One string ("%@ · %@"), the account name in the secondary colour; two lines at accessibility sizes.
                        Text("\(Text(r.title)) \u{00B7} \(Text(r.user).foregroundStyle(t.textSecondary))")
                            .font(.body.weight(.medium)).fixedSize(horizontal: false, vertical: true)   // wraps to its full height, never clipped
                        Text(AFCode.grouped(c.code)).font(.body.monospaced().weight(.medium))
                            .speechSpellsOutCharacters()   // VoiceOver reads the digits one by one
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
        AFMessage(symbol: "info.circle", title: m.saveFailed ? String(localized: "Couldn't save the password")
                              : m.itemError ? String(localized: "Couldn't fill this item") : String(localized: "Couldn't open your vault"),
                  text: msg, textId: "af-error", danger: true)
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    if m.linkedGone {
                        EmptyView()

                    } else if m.signedIn {
                        PrimaryButton(title: String(localized: "Try again"), id: "af-retry") { Task { await m.start() } }
                    }
                    Button("Cancel") { m.close() }.font(.headline).foregroundStyle(.primary).padding(.vertical, 8)
                        .accessibilityIdentifier("af-error-cancel")
                }
                .padding(.horizontal, 20).padding(.bottom, 8)
            }
    }
}

/// One suggestion row (PI-S08 / S08b): tile, title over user name, then "Used ..." or the host chip, then the chevron.
/// At accessibility text sizes the trailing pieces move under the user name and the text wraps instead of shrinking.
struct AFLoginRow: View {
    @Environment(\.theme) private var t
    @Environment(\.dynamicTypeSize) private var size
    let item: AFItem
    var used: String? = nil
    var chip: String? = nil
    /// Best match only: "app.example.com/login · Used 2 days ago".
    var match: String? = nil
    /// Item list after "Choose another item": the saved site and a 2FA badge tell items apart.
    var site: String? = nil
    var badge: String? = nil

    var body: some View {
        let big = size.isAccessibilitySize
        HStack(spacing: 12) {
            AFTile(side: 34) { Text(String(item.title.prefix(1)).uppercased()).font(.subheadline.weight(.semibold)) }
            VStack(alignment: .leading, spacing: 2) {
                Text(item.title).font(.callout.weight(.medium)).lineLimit(big ? 3 : 1).minimumScaleFactor(big ? 1 : 0.8)
                Text(item.user.isEmpty ? (AutoFillModel.siteLine(item.urls) ?? item.title) : item.user).font(.caption.monospaced()).foregroundStyle(t.textSecondary)
                    .lineLimit(big ? 2 : 1).minimumScaleFactor(big ? 1 : 0.8)
                if let site {
                    Text(site).font(.caption).foregroundStyle(t.textSecondary).lineLimit(big ? 2 : 1)
                        .accessibilityIdentifier("af-site-\(item.title)")
                }
                if let match {
                    Text(match).font(.caption).foregroundStyle(t.textSecondary).lineLimit(big ? 3 : 1).minimumScaleFactor(big ? 1 : 0.8)
                        .accessibilityIdentifier("af-match-\(item.title)")
                }
                if big { trailing }
            }
            .layoutPriority(1)
            Spacer(minLength: 4)
            if !big { trailing }
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(t.textQuaternary)
                .accessibilityHidden(true)
        }
        .contentShape(Rectangle())
    }

    @ViewBuilder private var trailing: some View {
        if let badge {
            Text(badge).font(.caption2.weight(.semibold)).lineLimit(1)
                .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
                .accessibilityIdentifier("af-2fa-badge-\(item.title)")
        }
        if let used { Text(used).font(.caption).foregroundStyle(t.textSecondary).lineLimit(1).fixedSize() }
        if let chip {
            Text(chip).font(.caption2.monospaced().weight(.medium)).lineLimit(1)
                .padding(.horizontal, 8).padding(.vertical, 4).background(t.tile, in: Capsule())
        }
    }
}

// MARK: update password (PI-S09, S09b, 09l). The app shows the same content through the Debug preview.

/// The body of the sheet for a save request once the vault is open: pick a login (PI-09l), the question (PI-S09), the
/// result (PI-S09b). No password is ever on screen.
struct AFSaveBody: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t

    var body: some View {
        switch m.saveStep {
        case .pick: pick
        case .confirm: confirm
        case .done, .saved: saved
        case .form: if let h = m.saveForm, let d = m.saveDraft { AFSaveFormView(host: h, draft: d) }
        }
    }

    // PI-S09
    private var confirm: some View {
        List {
            Section {
                if let r = m.saveTarget { loginRow(r, ticked: false) }
            } header: {
                heading(m.host.isEmpty ? String(localized: "Update saved password for this site?")
                                       : String(localized: "Update saved password for \(m.host)?"),
                        String(localized: "This site changed the password for this login."), id: "af-update-title")
            } footer: {
                Text("The old password stays in the login's history.")
            }
        }
        .listStyle(.insetGrouped)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 8) {
                PrimaryButton(title: String(localized: "Update"), busy: m.saving, id: "af-update") { Task { await m.updateSaved() } }
                Button("Not now") { m.close() }.font(.headline).foregroundStyle(.primary)
                    .padding(.vertical, 8).disabled(m.saving).accessibilityIdentifier("af-not-now")
            }
            .padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    // PI-S09b / 130: the login is in the vault. The PI-S09 layout with the entry row; no button, the sheet closes by itself.
    private var saved: some View {
        let r = m.savedEntry ?? m.saveTarget
        return AFSavedMoment(entry: r, host: m.host, onClose: { m.endSave() }, row: { e in loginRow(e, ticked: false) })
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
                heading(m.host.isEmpty ? String(localized: "Change password for this site")
                                       : String(localized: "Change password for \(m.host)"),
                        String(localized: "Pick the saved login to update."), id: "af-pick-title")
            }
            if m.saveRequest != nil {
                // PI-09l draws the field as its own box, the strength line under it on the sheet, and the header in
                // sentence case (not AFHeader's small caps). The frame's "New" button is left out (wave 10): the
                // password saved is the one the site submitted, never a generated one.
                Section {
                    HStack {
                        Text(m.saveRequest?.password ?? "").font(.callout.monospaced()).lineLimit(1).minimumScaleFactor(0.6)
                            .accessibilityIdentifier("af-new-password")
                        Spacer(minLength: 8)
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
                        .accessibilityHidden(true)   // the bars repeat the words beside them
                        Text(Self.strength(b))
                            .font(.footnote).foregroundStyle(t.textSecondary).lineLimit(1).fixedSize().padding(.leading, 4)
                    }
                    .listRowInsets(EdgeInsets(top: 10, leading: 2, bottom: 0, trailing: 2))
                }
            }
        }
        .listStyle(.insetGrouped)
        .safeAreaInset(edge: .bottom) {
            PrimaryButton(title: String(localized: "Use and update the login"), id: "af-pick-continue") { m.confirmPick() }
                .disabled(m.saveTarget == nil).padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    /// "Very strong · 112 bits": one whole string per strength, so each can be translated.
    private static func strength(_ b: Int) -> String {
        if b >= 100 { return String(localized: "Very strong \u{00B7} \(b) bits") }
        if b >= 75 { return String(localized: "Strong \u{00B7} \(b) bits") }
        if b >= 50 { return String(localized: "Fair \u{00B7} \(b) bits") }
        return String(localized: "Weak \u{00B7} \(b) bits")
    }

    private func heading(_ title: String, _ sub: String, id: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.headline).foregroundStyle(t.text).accessibilityAddTraits(.isHeader).accessibilityIdentifier(id)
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

/// The "Saved" moment: a green check, "Saved", the entry as the vault row looks, then the sheet closes after about 2 seconds with
/// no button. A success haptic and a VoiceOver announcement when it appears; with Reduce Motion nothing slides or scales.
struct AFSavedMoment<Row: View>: View {
    @Environment(\.theme) private var t
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let entry: AFItem?
    let host: String
    let onClose: () -> Void
    let row: (AFItem) -> Row
    static var closeAfter: Duration { .seconds(2) }
    @State private var shown = false

    var body: some View {
        VStack(spacing: 10) {
            AFTile(side: 56, radius: Radius.xl) {
                Image(systemName: "checkmark").font(.title2).foregroundStyle(t.green)
                    .frame(maxWidth: .infinity, maxHeight: .infinity).background(t.green.opacity(0.16))
            }
            .scaleEffect(reduceMotion || shown ? 1 : 0.6)
            Text("Saved").font(.title2.weight(.semibold)).multilineTextAlignment(.center).padding(.top, 8)
                .accessibilityAddTraits(.isHeader).accessibilityIdentifier("af-saved")
            if let e = entry {
                row(e).padding(14)
                    .background(t.tile.opacity(0.5), in: RoundedRectangle(cornerRadius: Radius.xl))
                    .padding(.top, 14)
                    .accessibilityElement(children: .combine).accessibilityIdentifier("af-saved-entry")
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 20).padding(.top, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .opacity(reduceMotion || shown ? 1 : 0)
        .task {
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            UIAccessibility.post(notification: .announcement, argument: String(localized: "Saved"))
            if reduceMotion { shown = true } else { withAnimation(.easeOut(duration: 0.25)) { shown = true } }
            try? await Task.sleep(for: Self.closeAfter)
            guard !Task.isCancelled else { return }
            onClose()
        }
    }
}

// MARK: one-time code pieces (PI-S07)

/// One field of the picked item (text insertion): label over its value (a password masked, with an eye to show it; a code live
/// with the seconds left), tap inserts, the copy icon copies. A value is only ever on screen, never logged.
struct AFFieldRow: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t
    let option: AFTextOption
    @State private var shown = false

    var body: some View {
        HStack(spacing: 10) {
            Button { m.insert(option) } label: {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(option.label).font(.caption).foregroundStyle(t.textSecondary)
                        value
                    }
                    Spacer(minLength: 4)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityIdentifier("af-field-\(option.label)")
            if option.isCode { ring }
            if option.secret && !option.isCode {
                Button { shown.toggle() } label: { Image(systemName: shown ? "eye.slash" : "eye").frame(width: 32, height: 32) }
                    .buttonStyle(.borderless).tint(t.textSecondary)
                    .accessibilityLabel(shown ? "Hide" : "Show").accessibilityIdentifier("af-reveal-\(option.label)")
            }
            Button { m.copy(option) } label: {
                Image(systemName: m.copiedId == option.id ? "checkmark" : "doc.on.doc").frame(width: 32, height: 32)
            }
            .buttonStyle(.borderless).tint(t.textSecondary)
            .accessibilityLabel("Copy").accessibilityIdentifier("af-copy-\(option.label)")
        }
        .listRowBackground(t.card)
    }

    @ViewBuilder private var value: some View {
        if option.isCode {
            TimelineView(.periodic(from: .now, by: 1)) { ctx in
                if let c = AutoFillModel.liveCode(secret: option.value, now: ctx.date) {
                    Text(AFCode.grouped(c.code)).font(.body.monospaced().weight(.medium)).speechSpellsOutCharacters()
                        .accessibilityIdentifier("af-field-code")
                } else {
                    Text("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}").font(.body.monospaced()).foregroundStyle(t.textSecondary)
                }
            }
        } else if option.secret && !shown {
            Text("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}").font(.body.monospaced()).foregroundStyle(t.textSecondary)
        } else {
            Text(option.value).font(.body.monospaced()).lineLimit(option.secret ? 3 : 1).minimumScaleFactor(0.8)
        }
    }

    @ViewBuilder private var ring: some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            if let c = AutoFillModel.liveCode(secret: option.value, now: ctx.date) {
                AFRing(remaining: Int(c.remaining), period: Int(c.period))
            }
        }
    }
}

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
            ScrollView {   // scrolls when large text does not fit
            VStack(spacing: Space.lg) {
                ZStack {
                    Circle().stroke(t.green, lineWidth: 3)
                    Image(systemName: "checkmark").font(.title.weight(.regular)).imageScale(.large).foregroundStyle(t.text)
                        .accessibilityHidden(true)
                }
                .frame(width: 112, height: 112).padding(.top, 48)
                Text("Pass is on").font(.largeTitle.bold()).multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader).accessibilityIdentifier("af-config-title")
                Text("Tap a login field in Safari or another app, then pick a login. Nothing is filled until you do.")
                    .font(.body).foregroundStyle(t.textSecondary).multilineTextAlignment(.center)
                VStack(spacing: 0) {
                    if !hasVault {
                        configRow("key", "Set up Pass first",
                                  "Open Pass to sign in, or to make a vault on this iPhone. Your logins show up here after that.",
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
            }
            .padding(.horizontal, 20)
            }
            .scrollBounceBehavior(.basedOnSize)
            .safeAreaInset(edge: .bottom) {
                PrimaryButton(title: String(localized: "Done"), id: "af-config-done", action: done).padding(.horizontal, 20).padding(.bottom, 8)
            }
            .navigationTitle("Pass").navigationBarTitleDisplayMode(.inline)
        }
    }

    private func configRow(_ symbol: String, _ title: LocalizedStringKey, _ text: LocalizedStringKey, id: String) -> some View {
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
