import BeebeebWide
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
    private(set) var model: AutoFillModel?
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
        model?.dropAhead()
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
                             saved: (() -> Void)? = nil, session: PassSession? = nil, sessionFetch: FillFetch? = nil, cached: Bool = false,
                             text: Bool = false, app: AppPage? = nil) {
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
        Task.detached { SaveMarker.tidy(); await RankBoost.lowerIfExpired() }   // 105: a raise from an earlier fill that was never lowered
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
        if let session { m.hidePasskeyRow = true; Task { await m.adopt(session, fetch: sessionFetch, cached: cached) }; return }
        // Face ID first when it is set up; the sheet shows the locked frame while it runs (PI-09).
        startWhenVisible { await m.start() }
    }

    /// The sheet on screen; replaced when the passkey sheet hands over to the password list.
    private var hosted: UIViewController?

    private func embed<V: View>(_ root: V) {
        if let old = hosted {
            old.willMove(toParent: nil); old.view.removeFromSuperview(); old.removeFromParent()
        }
        let hosting = UIHostingController(rootView: root.environment(\.bbWidth, .narrow).bbColumn(560).bbWideRoot())   // on an iPad a column in the middle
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

    /// The vault is locked every time the extension starts, so a save always needs the sheet: also for iOS's second request of one
    /// sign-up (130). Only the open vault can say that a password is saved (147).
    @available(iOS 26.2, *)
    override func performWithoutUserInteractionIfPossible(savePasswordRequest: ASSavePasswordRequest) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain,
                                                          code: ASExtensionError.userInteractionRequired.rawValue))
    }

    @available(iOS 26.2, *)
    override func prepareInterface(for savePasswordRequest: ASSavePasswordRequest) {
        Self.logIdentifiers("save", [savePasswordRequest.serviceIdentifier])
        AutoFillModel.textLog.notice("save request event=\(String(describing: savePasswordRequest.event)) hasUser=\(!savePasswordRequest.credential.user.isEmpty)")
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
            m.passwordFallback = { [weak self, f = m.fetch] session, record in
                self?.passkeyModel = nil
                self?.presentList(page: page, recordIdentifier: record, session: session, sessionFetch: f, cached: cached)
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
    /// In a vault the account may only read: never offered for an update.
    var readOnly = false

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
            // A field that is a one-time code hands over the code, never its secret; one that can't be read stays dots.
            let isCode = f.kind == "otp" && (try? totpState(secretOrUri: f.value, unixSecs: 0)) != nil
            out.append(AFTextOption(id: f.id, label: f.name, value: f.value, secret: f.isSecret && !isCode, isCode: isCode))
        }
        if !item.notes.isEmpty { out.append(AFTextOption(id: "notes", label: String(localized: "Note"), value: item.notes, secret: true)) }
        return out
    }
}

/// What `AutoFillModel.logins` keeps of the secrets (see `AFItem`).
struct AFKeep: Sendable {
    var totp = false
    /// Text insertion: every item type, not only the login-bearing ones. Never the Beebeeb Pass entry: its secrets are
    /// shown in the app only, which asks for Face ID or the password and does not take the iPhone passcode.
    var allTypes = false
    /// A save request: keep the password of the logins whose websites match this page.
    var passwordsFor: SitePage? = nil
    /// A save request from an app with no website: keep the password of the logins linked to this App ID.
    var passwordsForApp: String? = nil
    /// A save request: also of the login with this id, the one the sign-up was saved as a moment ago.
    var passwordOf: String? = nil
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
}

/// The extension's requests. The unlock asks the server for the vault list only to hear whether the session still stands;
/// here every unlock is followed by a read that hears the same, so that one question is not waited for: it is answered
/// "no network", and the unlock goes on as it does offline.
/// A session the server ended reads as "no network" from then on (`EndedSessionFetch.code`), so the sheet fills from the sealed
/// copies as the app does (146). A revoked device is not that: its 401 goes through and nothing is filled.
nonisolated final class FillFetch: HttpFetch, @unchecked Sendable {
    private let net: URLSessionFetch
    private let lock = NSLock()
    private var unlocking = 0
    private var ended: Bool
    private var known: PassState?
    /// `ended`: the app already heard it (`KeyStore.sessionEnded`), nothing is asked. `known`: what the server last said
    /// about the plan (`PassKnown.load()?.state`), nil for the offline vault and with an older server.
    init(base: String, ended: Bool = false, known: PassState? = nil) {
        net = URLSessionFetch(base: base); self.ended = ended; self.known = known
    }

    /// The token of the latest request (`URLSessionFetch.currentToken`).
    var currentToken: String? { net.currentToken }
    /// The plan state this fetch goes by: `offline` stops every `/v1/pass/` request.
    var planState: PassState? { lock.withLock { known } }
    /// Why the server says nothing: the plan or the session ended, else there is no line.
    var silence: Error {
        let (e, k) = lock.withLock { (ended, known) }
        return FetchError.Network(message: k == .offline ? PassKnown.code : e ? EndedSessionFetch.code : "offline")
    }

    /// Asks the plan again when it ended, so somebody who paid gets the server back; keeps the state this fetch goes by.
    func askIfEnded(_ s: PassSession) {
        let st = planState
        if st == .readOnly || st == .offline { PassKnown.askIfEnded(s) }
        let k = PassKnown.load()?.state
        lock.withLock { known = k }
    }

    private func live(_ path: String) throws {
        let (e, k) = lock.withLock { (ended, known) }
        if e { throw FetchError.Network(message: EndedSessionFetch.code) }
        if k == .offline, path.hasPrefix("/v1/pass/") { throw FetchError.Network(message: PassKnown.code) }
    }
    private func check(_ status: UInt16, _ body: @autoclosure () -> String) throws {
        let text = body()
        if status == 403, let now = planRefusal(status: status, body: text, known: planState) {
            lock.withLock { known = now }
            PassKnown.refused(now)
            return   // the reply goes on to the crate as it is
        }
        guard status == 401, !text.contains("device_revoked") else { return }
        lock.withLock { ended = true }
        throw FetchError.Network(message: EndedSessionFetch.code)
    }

    func unlock<T>(_ work: () throws -> T) rethrows -> T {
        lock.withLock { unlocking += 1 }
        defer { lock.withLock { unlocking -= 1 } }
        return try work()
    }

    func request(method: String, path: String, body: String?, token: String?) throws -> HttpReply {
        if method == "GET", path == "/v1/pass/vaults", lock.withLock({ unlocking > 0 }) { throw FetchError.Network(message: "asked later") }
        try live(path)
        let r = try net.request(method: method, path: path, body: body, token: token)
        try check(r.status, r.body)
        return r
    }
    func requestWithHeaders(method: String, path: String, body: String?, token: String?, headers: [String: String]) throws -> HttpReply {
        try live(path)
        let r = try net.requestWithHeaders(method: method, path: path, body: body, token: token, headers: headers)
        try check(r.status, r.body)
        return r
    }
    func requestBytes(method: String, path: String, body: Data?, contentType: String?, token: String?) throws -> HttpBytesReply {
        try live(path)
        let r = try net.requestBytes(method: method, path: path, body: body, contentType: contentType, token: token)
        try check(r.status, String(decoding: r.body, as: UTF8.self))
        return r
    }
}

/// pass-ios-launch 145: the one item a request names, read on its own: no list, no other item opened, no wait for the network
/// beyond `wait`. Offline vault: from its store. Account: from the sealed copy the app keeps (`ItemCache`), while the server is
/// asked for changes since that copy.
nonisolated enum OneItem {
    /// How long a fill waits for the server to name a newer copy. No answer by then (or no network): the copy on this iPhone
    /// is filled, and the answer is written into the copy when it comes, so the next fill has it.
    static let wait: TimeInterval = 0.3

    struct Ref: Sendable, Equatable {
        let vault: String, id: String
        /// "<vaultId>/<itemId>" (a passkey's record has a third part).
        init?(record: String?) {
            guard let p = record?.split(separator: "/"), p.count >= 2 else { return nil }
            vault = String(p[0]); id = String(p[1])
        }
    }

    enum Read: Sendable {
        /// The item's JSON.
        case item(String)
        /// Deleted, trashed, or in a vault this account left.
        case gone
        /// Cannot be read on its own (no copy yet, another key): the caller reads the vaults as before.
        case unknown
        /// The server refused the account (this device was revoked): nothing is filled.
        case refused(Error)
    }

    /// The pull of the changes since the copy.
    typealias Reply = Answer<String>

    /// Work on another thread, answered or not.
    final class Answer<T: Sendable>: @unchecked Sendable {
        private let cond = NSCondition()
        private var result: Result<T, Error>?
        func set(_ r: Result<T, Error>) { cond.lock(); result = r; cond.broadcast(); cond.unlock() }
        func value(within seconds: TimeInterval) -> Result<T, Error>? {
            cond.lock(); defer { cond.unlock() }
            let end = Date().addingTimeInterval(seconds)
            while result == nil, cond.wait(until: end) {}
            return result
        }
    }

    static func local(_ s: PassSession, _ ref: Ref) -> Read {
        do { return try s.storedItem(vaultId: ref.vault, itemId: ref.id).map(live) ?? .gone } catch { return .unknown }
    }

    /// `copy` is opened first, so it is in hand when the pull holds the session. `beforePull`: what else the caller needs the
    /// session for; after it the session can be busy until the pull ends or times out.
    static func account(_ s: PassSession, _ copy: ItemCache.Sealed?, wait: TimeInterval = wait, beforePull: () -> Void = {}) -> (read: Read, reply: Reply?) {
        guard let copy, let held = try? ItemCache.open(session: s, copy) else { return (.unknown, nil) }
        beforePull()
        let reply = Reply()
        DispatchQueue.global(qos: .userInitiated).async {
            reply.set(Result { try s.pullItemsLive(vaultId: copy.vault, since: copy.revision) })
        }
        return (decide(held: held, id: copy.id, reply: reply.value(within: wait)), reply)
    }

    /// The newest form known: the server's when it answered, else the copy. A server that refuses is not "offline".
    static func decide(held: String, id: String, reply: Result<String, Error>?) -> Read {
        switch reply {
        case nil: return live(held)
        case .failure(let e)?:
            if ItemCache.isGone(e) { return .gone }
            return refuses(e) ? .refused(e) : live(held)
        case .success(let json)?:
            guard let rows = try? ItemCache.rows(json).rows, let row = rows.first(where: { $0.id == id }) else { return live(held) }
            guard !row.deleted, let now = row.json else { return .gone }
            return live(now)
        }
    }

    private static func live(_ json: String) -> Read { item(json)?.trashed == nil ? .item(json) : .gone }

    static func item(_ json: String) -> PassItem? { try? JSONDecoder().decode(PassItem.self, from: Data(json.utf8)) }

    /// The server said no to this device (this device was revoked); a busy, missing or ended server did not.
    static func refuses(_ e: Error) -> Bool {
        guard httpStatus(e) == 401 else { return false }
        return true
    }

    /// The crate's "http <status>: ..." (TransportError::Http); nil for any other error.
    static func httpStatus(_ e: Error) -> Int? {
        guard case PassFfiError.Failed(let m) = e, m.hasPrefix("http ") else { return nil }
        return Int(m.dropFirst(5).prefix { $0.isNumber })
    }
}

/// The server's side of a save whose question was asked from the copies on this iPhone: every vault as the server has it now. It
/// asks over a session of its own, so a line that answers nothing never holds the one the save writes with.
nonisolated final class SaveServer: @unchecked Sendable {
    struct List: Sendable { let items: [AFItem]; let vaults: [VaultInfo] }

    private let net: PassSession
    private let read: @Sendable () throws -> List
    private let why: @Sendable () -> Error
    private let lock = NSLock()
    private var answer = OneItem.Answer<List>()
    private var asked = Date.distantPast
    /// When somebody last waited for it in vain.
    private var gaveUp = Date.distantPast

    /// Asks at once. `why`: what a missing answer means.
    init(net: PassSession, read: @escaping @Sendable () throws -> List, why: @escaping @Sendable () -> Error) {
        self.net = net; self.read = read; self.why = why
        ask()
    }

    private func ask() {
        let a = OneItem.Answer<List>(), read = read
        lock.withLock { answer = a; asked = Date() }
        DispatchQueue.global(qos: .userInitiated).async { a.set(Result { try read() }) }
    }

    /// The answer, waited for until `limit` seconds after the question. nil: none by then. Never on the main actor.
    func value(atMost limit: TimeInterval) -> Result<List, Error>? {
        let (a, since) = lock.withLock { (answer, asked) }
        let r = a.value(within: max(0, limit - Date().timeIntervalSince(since)))
        if case .success? = r { return r }
        lock.withLock { gaveUp = Date() }
        return r
    }

    /// The answer for a save that is about to write. There was none before the tap: the person may have a line again by now, so
    /// `again` seconds more, with a new question when the last one failed.
    func now(atMost limit: TimeInterval, again: TimeInterval = 5) -> Result<List, Error> {
        let (a, since, last) = lock.withLock { (answer, asked, gaveUp) }
        let had = a.value(within: 0)
        if case .success? = had { return had! }
        if had == nil, Date().timeIntervalSince(since) < limit { return value(atMost: limit) ?? .failure(why()) }
        if Date().timeIntervalSince(last) < 2 { return had ?? .failure(why()) }   // heard a moment ago
        if had != nil { ask() }
        return lock.withLock({ answer }).value(within: again) ?? .failure(why())
    }

    /// The save is over. A request that still runs holds this session, so nobody waits for its lock.
    func end() { let net = net; AfterFill().run { net.lock() } }
}

/// What still has to be written when the fill is already handed over (last use, identities, the copy): iOS may suspend the
/// extension once the request is complete, so the work runs as an expiring activity.
nonisolated final class AfterFill: @unchecked Sendable {
    private let sem = DispatchSemaphore(value: 0)
    /// Before the request completes.
    init() {
        let sem = sem
        ProcessInfo.processInfo.performExpiringActivity(withReason: "Saving the last use of a login") { expired in
            if expired { sem.signal() } else { sem.wait() }
        }
    }
    /// After it.
    func run(_ work: @escaping @Sendable () async -> Void) {
        let sem = sem
        Task.detached(priority: .utility) { await work(); sem.signal() }
    }
}

/// The login a save wrote: where it is, and the title and user name it holds.
struct AFWritten: Sendable { let vault: String; let id: String; let title: String; let user: String }

/// What a save request carries (iOS 26.2). The password is never logged.
struct AFSaveRequest {
    var user: String
    var password: String
    /// The request's own title, nil when it has none (the new login is then named after the registrable domain).
    let title: String?
    /// False for iOS's `.generatedPasswordFilled` event: it must not ask the person anything (Apple's doc), so it saves at once
    /// and then shows Saved like every other save.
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
    /// The login that could not be saved is sealed on this iPhone (`UnsavedLogins`).
    @Published var saveKept = false
    /// Why a kept password did not reach the vault (`AppModelMessage.keptCause`); nil when nothing is kept.
    @Published var keptCause: AppModelMessage.KeptCause?
    /// The error state is a kept password: no Cancel at the top, and Done closes the sheet.
    var keptError: Bool { if case .error = phase { return saveKept }; return false }
    /// The password the failed form held; it can differ from the request's.
    private var formPassword: String?
    /// The password in the site's form, shown with Copy wherever a save cannot go on. nil outside a save request.
    var unsavedPassword: String? {
        guard mode == .save, let p = formPassword ?? saveRequest?.password, !p.isEmpty else { return nil }
        return p
    }
    /// The login this sign-up was saved as without asking (a generated password, no user name yet). Updating another login with
    /// the password takes its place: it goes to the trash then.
    @Published private(set) var temporary: AFItem?
    /// Logins of this vault that are still only on this iPhone.
    @Published var unsaved: [UnsavedLogins.Entry] = []
    /// `.form` step (106): the new login's whole item form, prefilled from the request.
    @Published var saveForm: AFEditorHost?
    @Published var saveDraft: Draft?
    /// The error belongs to one item (nothing to fill, gone), not to the vault: the sheet's title says so.
    @Published var itemError = false
    /// The plan still lets this account write in Pass; false: what cannot be written is not offered.
    @Published private(set) var canWrite = true
    /// The error is an ended plan with nothing on this iPhone to fill: the sheet's title says so.
    @Published var nothingHere = false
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
    private let fetch: FillFetch
    private let session: PassSession
    /// The unlocked session, held from unlock until a pick or Cancel so the use can be written (then locked).
    private var openSession: PassSession? { didSet { if openSession == nil { saveServer = nil } } }
    /// Set while the question of a save stands on the copies alone: what the server says still counts before anything is written.
    private var saveServer: SaveServer? { didSet { if oldValue !== saveServer { oldValue?.end() } } }
    /// How long a save waits for that answer, counted from the question to the server. None by then: the login waits on this iPhone.
    var saveWait: TimeInterval = 15
    /// A save is waiting for the answer already, and decides on it itself.
    private var heeding = false
    /// "Save as new login" was tapped: a login of the site that turns up later does not bring the question back.
    private var wantsNew = false
    /// The question is there because another password still waits for that login (`asksOverWaiting`), not because of the vault.
    private var overWaiting = false
    /// Tapped, and not sealed yet as what it will be: a sheet that closes now leaves the password waiting (`dropAhead`).
    private var tapped = false
    /// The user name iOS sent: the form can change it, and iOS's second request of this sign-up still carries this one.
    private var sentUser: String?
    /// What the form held besides the password and the user name, when its Save turned into a change of a login the vault has.
    private var typed: (draft: Draft, json: String)?
    /// The save waits for the server before it asks or says anything; the sheet says so.
    @Published private(set) var asksServer = false
    /// The vault list the save decision was made on (`saveList`), so a new login asks for it no more.
    private var savingVaults: [VaultInfo] = []
    private var finishing = false
    /// The request ended, by Cancel or as saved: iOS is told once.
    private var ended = false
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
        let local = localExists(storage: GroupStorage.shared)
        fetch = FillFetch(base: base, ended: KeyStore().sessionEnded, known: local ? nil : PassKnown.load()?.state)
        session = PassSession.signedOut(fetch: fetch)
        isLocal = local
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

    /// Hands the login back, then records the use for this login and page in the login's own vault and locks (`finish`).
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
        let cache = readsCache, changes = changes
        Task {
            if let changes { await Self.settled(changes, atMost: OneItem.wait) }   // a newer copy may be on its way
            let changed = refreshed.contains("\(r.vaultId)/\(r.id)")
            let read = await Task.detached(priority: .userInitiated) { Self.readLogin(s, r, cache: cache, changed: changed) }.value
            picking = false
            guard !ended else { return }   // cancelled while it was read
            switch read {
            case .found(let user, let password, let totp):
                fillTotp = Self.codeSecret(totp: totp, urls: r.urls, host: page.host)
                if app == nil, addSite, Site.needsWebsite(urls: r.urls, page: page) {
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

    /// Returns when `work` is done, or after `seconds` (the work goes on).
    nonisolated static func settled(_ work: Task<Void, Never>, atMost seconds: TimeInterval) async {
        let gate = FillGate()
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
            Task.detached { await work.value; if gate.fire() { c.resume() } }
            Task.detached { try? await Task.sleep(for: .seconds(seconds)); if gate.fire() { c.resume() } }
        }
    }

    /// Writes `app` into the login's `apps` (`AppLinks.linked`, one merged save; the offline vault's session writes its
    /// local store). A read-only vault, a login gone or no network only means it is not linked.
    nonisolated static func writeAppLink(_ s: PassSession, target: AFItem, app: AppPage) throws {
        guard let row = try ItemCache.row(session: s, vaultId: target.vaultId, itemId: target.id), let json = row.json,
              let item = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else {
            throw PassFfiError.Failed(message: String(localized: "This login is no longer in your vault."))
        }
        let next = AppLinks.linked(item, app: app, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard (next["apps"] as? [Any])?.count != (item["apps"] as? [Any])?.count else { return }   // already linked
        guard let j = PasskeyModel.json(next) else { throw PassFfiError.Failed(message: String(localized: "Something went wrong.")) }
        try AFWrite(vault: target.vaultId, id: target.id, title: target.title, json: j, base: json, revision: row.revision).save(s)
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
                func add() throws {
                    guard let w = try Self.change(s, p.item, website: pg) else { throw Self.goneError }
                    try w.save(s)
                }
                return Result {
                    // Another device changed the websites meanwhile: once more on what is there now.
                    do { try add() } catch PassFfiError.Conflict { try add() }
                }
            }.value
            addingSite = false
            guard !ended else { return }   // cancelled while it was written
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
    /// the vault's sealed copy on this iPhone (`ItemCache`) or the offline vault's store: that one item only. The network is
    /// asked only when the copy misses the login, or when a change to it could not be written into the copy (`changed`):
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
        guard let item = readItem(s, r, cache: cache, changed: changed) else { return .gone }
        return loginRead(user: item.username, password: item.password, totp: item.totp)
    }

    /// Code mode: the code is read at the tap, so the value handed back is the one the row showed (or the next).
    func chooseCode(_ r: AFItem) {
        guard let c = codeState(r, now: .now) else { return }
        let code = c.code
        finish(r) { [weak self] in self?.pickCode?(code) }
    }

    /// Hands the credential over first; everything that is not the fill comes after it (`AfterFill`): the QuickType ranks and
    /// the codes' order, the last use, the app link, the changes the server named, the lock. `reply`: the pull a direct fill
    /// (`fillNamed`) started, with the copy it was made against.
    private func finish(_ r: AFItem, reply: (OneItem.Reply, ItemCache.Sealed)? = nil, deliver: @escaping @MainActor () -> Void) {
        guard !finishing, !ended else { return }
        finishing = true
        let s = openSession; openSession = nil
        let here = !host.isEmpty || app != nil
        // The next one-time-code request may come at once: this record is the only write before the fill.
        if here, mode == .passwords { LastFill.record(itemId: r.id, vaultId: r.vaultId, host: host) }
        guard let s else { deliver(); return }
        let after = AfterFill()
        deliver()
        let pg = page, app = app, passwords = mode == .passwords, cached = readsCache || reply != nil
        let shown = all.isEmpty ? nil : (items: all, usages: usages)
        after.run {
            if here { await Self.recordFill(s, r, page: pg, app: app, passwords: passwords, shown: shown, cached: cached) }
            if let (reply, copy) = reply, case .success(let json)? = reply.value(within: 30) {
                ItemCache.apply(session: s, vaultId: copy.vault, from: copy.revision, reply: json)
            }
            PassKnown.askIfEnded(s)
            s.lock()
        }
    }

    /// `shown`: the list the sheet had, nil after a direct fill (the vaults are read here only when the codes' order needs them).
    nonisolated private static func recordFill(_ s: PassSession, _ r: AFItem, page: SitePage, app: AppPage?, passwords: Bool,
                                               shown: (items: [AFItem], usages: [LoginUsage])?, cached: Bool) async {
        let record = "\(r.vaultId)/\(r.id)", host = page.host
        // 105: the code the QuickType bar offers next is the filled login's (a one-tap fill ends here as well as a list pick).
        if passwords, !host.isEmpty {
            let before = RankBoost.load()?.codes?.filter { RankBoost.related($0.host, host) }
            await RankBoost.raise(record: record, label: r.label, code: r.hasCode, urls: r.urls, host: host, codes: before)
            Task.detached { try? await Task.sleep(for: .seconds(LastFill.ttl + 1)); await RankBoost.lowerIfExpired() }
        }
        var use = LoginUsage(vaultId: r.vaultId)
        if let app, host.isEmpty { use.record(itemId: r.id, app: app) } else { use.record(itemId: r.id, page: page) }
        use.save(session: s, vaultId: r.vaultId)
        if passwords, !host.isEmpty, r.hasCode,
           let items = shown?.items ?? (try? logins(s, keep: AFKeep(), cached: cached).items) {
            let codes = CodeOrder.codes(items, usages: (try? loadUsages(s)) ?? shown?.usages ?? [], host: host)
            RankBoost.keep(codes: codes)
            await CodeOrder.store(codes, first: record)
        }
        // First pick in this app: its App ID goes into the login, and QuickType offers the login in the app next time.
        if passwords, let app, !r.apps.contains(app.id), (s.isLocal() || PassKnown.canWrite), (try? writeAppLink(s, target: r, app: app)) != nil {
            await PasskeyIdentities.sync(session: s)
        }
    }

    // MARK: logins still waiting to be saved (UnsavedLogins)

    /// Those for the page or app that asks; all of them when iOS names neither.
    var unsavedHere: [UnsavedLogins.Entry] {
        guard mode == .passwords else { return [] }
        let any = app == nil && page.host.isEmpty
        return unsaved.filter { any || isHere($0) }
    }

    private func isHere(_ u: UnsavedLogins.Entry) -> Bool {
        if let app { return u.item.apps.contains { $0.id == app.id } }
        let pg = page
        return u.item.urls.contains { Site.match(saved: $0, page: pg) != nil }
    }

    func fill(_ u: UnsavedLogins.Entry) {
        guard !finishing, !picking, !ended else { return }
        finishing = true
        let s = openSession; openSession = nil
        pick(u.item.username ?? "", u.item.password ?? "")
        Task.detached { s?.lock() }
    }

    func forget(_ u: UnsavedLogins.Entry) {
        UnsavedLogins.forget(u.id)
        unsaved.removeAll { $0.id == u.id }
    }

    // MARK: text insertion (iOS 18): pick an item, then one of its fields

    /// Reads the picked item from the open session (the sealed copy when it has one, as a login pick does) and lists its fields.
    func chooseForText(_ r: AFItem) {
        guard r.type != "account", !finishing, !picking, let s = openSession else { return }
        picking = true
        let cache = readsCache, changes = changes
        Task {
            if let changes { await Self.settled(changes, atMost: OneItem.wait) }
            let changed = refreshed.contains("\(r.vaultId)/\(r.id)")
            let options = await Task.detached(priority: .userInitiated) {
                Self.readItem(s, r, cache: cache, changed: changed).map { AFTextOption.options($0) }
            }.value
            picking = false
            guard !ended else { return }   // cancelled while it was read
            guard let options else {
                s.lock(); openSession = nil
                phase = .error(String(localized: "This item is no longer in your vault."))
                return
            }
            textOptions = options; textItem = r
        }
    }

    /// The item's decoded form; nil: deleted, trashed or not in the vault any more.
    nonisolated static func readItem(_ s: PassSession, _ r: AFItem, cache: Bool, changed: Bool) -> PassItem? {
        guard let item = storedItem(s, r, cache: cache, changed: changed) else { return nil }
        // A password changed here that the vault does not have yet is the newest one.
        return UnsavedLogins.newest(item, UnsavedLogins.waiting(session: s, vaultId: r.vaultId, login: r.id))
    }

    nonisolated private static func storedItem(_ s: PassSession, _ r: AFItem, cache: Bool, changed: Bool) -> PassItem? {
        autoreleasepool {
            if !cache, let ref = OneItem.Ref(record: "\(r.vaultId)/\(r.id)") {
                switch OneItem.local(s, ref) {
                case .item(let j): return OneItem.item(j)
                case .gone: return nil
                case .unknown, .refused: break
                }
            }
            let copy = cache ? ItemCache.sealed(vaultId: r.vaultId, itemId: r.id) : nil
            let held = copy.flatMap { try? ItemCache.open(session: s, $0) }.flatMap(OneItem.item).flatMap { $0.trashed == nil ? $0 : nil }
            if let held, !changed { return held }
            guard let json = try? s.pullItems(vaultId: r.vaultId, since: held == nil ? 0 : copy?.revision ?? 0) else { return held }
            if let live = try? Decode.items(json, vault: r.vaultId).first(where: { $0.id == r.id }) { return live.item }
            // Pulled but not live: trashed or deleted since the copy (it is in the changes), or never there.
            if let held, let d = try? ItemCache.rows(json), !d.rows.contains(where: { $0.id == r.id }) { return held }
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
        /// This device only: never in a backup, also not an encrypted one.
        nonisolated final class KeychainStore: Store {
            private let service: String
            init(service: String) { self.service = service }
            nonisolated private var query: [CFString: Any] {
                [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: "ledger"]
            }
            nonisolated func load() -> Data? {
                var r: CFTypeRef?
                let q = query.merging([kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne]) { $1 }
                return SecItemCopyMatching(q as CFDictionary, &r) == errSecSuccess ? r as? Data : nil
            }
            nonisolated func save(_ d: Data?) {
                SecItemDelete(query as CFDictionary)
                guard let d else { return }
                let q = query.merging([kSecValueData: d, kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]) { $1 }
                SecItemAdd(q as CFDictionary, nil)
            }
        }
        nonisolated static let keychain = KeychainStore(service: service)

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

    /// The password is already saved: nothing written. A login with the request's user name: PI-S09. A user name none of the
    /// site's logins has: a new login (a second account), never the pick list, so another user name's password is not
    /// overwritten. No user name: PI-S09 for one login, PI-09l for several; a request that must not ask (`interactive` false: a
    /// generated password just filled) is a new login then, whatever the site has (141): the submit that follows says whose it is.
    /// Logins of the page's own address (`exact`) go before those of another address of the same site. A login in a vault the
    /// account may only read counts as saved, but is never updated.
    /// `remembered`: the login an earlier request of this sign-up was saved as; `unasked`: without a question.
    nonisolated static func saveChoice(matches: [AFItem], user: String, password: String, remembered: AFItem? = nil,
                                       interactive: Bool = true, unasked: Bool = false, exact: (AFItem) -> Bool = { _ in true }) -> SaveChoice {
        func isUser(_ r: AFItem) -> Bool { !user.isEmpty && r.user.caseInsensitiveCompare(user) == .orderedSame }
        let own = matches.filter { !$0.readOnly }
        // This sign-up already saved the password as a login (first write): later writes only update it.
        if let g = remembered {
            let current = matches.first(where: { $0.id == g.id && $0.vaultId == g.vaultId }) ?? g
            if !current.user.isEmpty, user.isEmpty || isUser(current) { return .done }
            if current.user.isEmpty {
                let others = own.filter { !($0.id == g.id && $0.vaultId == g.vaultId) && !$0.user.isEmpty && exact($0) }
                if others.contains(where: { isUser($0) && $0.password == password }) { return .done }
                // The site has a login with this user name, and this request may not ask: the password stays in the nameless login
                // until the submit asks to update that one. A name here would make two logins with it.
                if !interactive, own.contains(where: isUser) { return .done }
                // A changed password, not a new account: the site's own login with this user name gets it. With no user name the
                // person says which, but only when the first save asked nothing.
                let changed = !interactive ? [] : others.filter { user.isEmpty ? unasked : isUser($0) }
                if user.isEmpty, changed.count > 1 { return .pick(changed) }
                if let t = changed.first { return .confirm(t) }
                return user.isEmpty ? .done : .fillUser(current)
            }
        }
        let named = user.isEmpty ? own : own.filter(isUser)
        let here = named.filter(exact)
        let pool = here.isEmpty ? named : here
        if pool.contains(where: { $0.password == password }) { return .done }
        if here.isEmpty, matches.contains(where: { $0.readOnly && $0.password == password && (user.isEmpty || isUser($0)) }) { return .done }
        // A generated password saved before the form was submitted has no user name yet: the submit finds it, no duplicate.
        if let g = own.first(where: { $0.user.isEmpty && $0.password == password }), here.isEmpty { return .fillUser(g) }
        guard interactive, let t = pool.first else { return .new }
        return user.isEmpty && pool.count > 1 ? .pick(pool) : .confirm(t)
    }

    /// The login has the page's own address (scheme, host and port). In an app every linked login has.
    private func isExact(_ r: AFItem) -> Bool { page.host.isEmpty || !Site.needsWebsite(urls: r.urls, page: page) }

    /// The question is about a login of another address of the site (a sibling host, another port): a new login comes first then,
    /// because an update takes the other address's password.
    var newLoginFirst: Bool { (saveStep == .pick ? saveCandidates.first : saveTarget).map { !isExact($0) } ?? false }

    /// `saveChoice` over the site's logins, as the list has them now.
    private func decide(_ req: AFSaveRequest) -> (choice: SaveChoice, matches: [AFItem], earlier: (login: AFItem, asked: Bool)?) {
        let scored = all.compactMap { r in siteScore(r).map { (item: r, exact: isExact(r), score: $0) } }.sorted { a, b in
            if a.exact != b.exact { return a.exact }
            if a.score != b.score { return a.score > b.score }
            return a.item.title.localizedCaseInsensitiveCompare(b.item.title) == .orderedAscending
        }
        // An app with no website: its candidates are the logins linked to the App ID.
        var matches = scored.map { $0.item }
        if let app, page.host.isEmpty { matches = Self.appSaveMatches(all, app: app) }
        let earlier = earlierSave(req)
        return (Self.saveChoice(matches: matches, user: req.user, password: req.password, remembered: earlier?.login,
                                interactive: req.interactive, unasked: earlier != nil, exact: isExact), matches, earlier)
    }

    /// The person is asked something. Everything else a save does by itself, or says that it is done, and that waits for the server.
    private func asksPerson(_ req: AFSaveRequest) -> Bool {
        let d = decide(req)
        if d.earlier?.asked == true { return false }
        switch d.choice {
        case .confirm, .pick: return true
        case .new: return req.interactive && d.earlier == nil && !LastSaveVault.writable(savingVaults).isEmpty
        case .done, .fillUser: return false
        }
    }

    /// The answer that was still on its way when the sheet showed. A question that nobody answered yet changes with it.
    private func followServer(_ req: AFSaveRequest, asked: Bool) {
        guard let server = saveServer, let s = openSession else { return }
        let limit = asked ? 60 : saveWait
        Task {
            let r = await Task.detached(priority: .userInitiated) { server.value(atMost: limit) }.value
            guard openSession === s, saveServer === server, !heeding, !tapped, !ended else { return }
            switch r {
            // An open form stays as it is: its Save asks the server itself, with what was typed.
            case .success? where asked && saveStep == .form: return
            case .success(let l)?:
                take(l)
                if asked { askAnew(req); return }
            case .failure(let e)? where OneItem.refuses(e): failSave(e); return
            default: if asked { return }
            }
            asksServer = false; phase = .ready
            resolveSave(req)
        }
    }

    private func take(_ l: SaveServer.List) {
        all = l.items; savingVaults = l.vaults
        saveServer = nil
    }

    private static func isSame(_ a: AFItem, _ b: AFItem?) -> Bool { a.id == b?.id && a.vaultId == b?.vaultId }

    /// The list is the server's now: the question on screen stays when it is still the right one.
    private func askAnew(_ req: AFSaveRequest) {
        let d = decide(req)
        switch (saveStep, d.choice) {
        case (.confirm, .confirm(let t)) where Self.isSame(t, saveTarget):
            saveTarget = t
            temporary = d.earlier.flatMap { $0.login.user.isEmpty ? $0.login : nil }
        case (.pick, .pick(let list)) where list.contains(where: { Self.isSame($0, saveTarget) }),
             (.confirm, .pick(let list)) where list.contains(where: { Self.isSame($0, saveTarget) }):
            saveCandidates = list
            saveTarget = list.first { Self.isSame($0, saveTarget) }
        default: resolveSave(req)
        }
    }

    /// What the server says about a save that is about to write.
    private enum Word {
        case known           // the list was the server's already
        case news            // it is now: decide once more
        case silent(Error)   // no answer: the login waits on this iPhone
        case closed          // the sheet went away meanwhile
    }

    private func serverWord() async -> Word {
        guard let server = saveServer else { return .known }
        heeding = true
        asksServer = true   // a sheet with nothing else on it says that it waits
        defer { asksServer = false }
        let limit = saveWait
        let r = await Task.detached(priority: .userInitiated) { server.now(atMost: limit) }.value
        guard saveServer === server else { return .closed }
        switch r {
        case .success(let l): take(l); return .news
        case .failure(let e): return .silent(e)
        }
    }

    /// Seals what the person just chose before the save waits for the server, so a sheet that closes meanwhile loses nothing and
    /// makes no second login later. Returns the new entries, for a save that turns out to be another one.
    private func hold(_ s: PassSession, asked: Bool, _ make: @escaping @Sendable () throws -> AFWrite?) async -> Set<String> {
        tapped = true
        let before = ahead
        let ids: Set<String>? = await Task.detached(priority: .userInitiated) {
            guard let w = try? make() else { return nil }
            let had = UnsavedLogins.ids()
            guard UnsavedLogins.keep(session: s, vaultId: w.vault, itemId: w.id, json: w.json, before: w.base, asked: asked) != nil else { return nil }
            return UnsavedLogins.ids().subtracting(had)
        }.value
        guard let ids else { return [] }   // `tapped` stays: the password sealed at the start is the one that waits then
        tapped = false
        if ahead == nil, let before { UnsavedLogins.forget(before.id) }   // closed while this one was sealed: one entry is enough
        return ids
    }

    /// The write that is not tried, because the server gives no answer: the login waits on this iPhone (`UnsavedLogins`).
    nonisolated private static func waiting(_ s: PassSession, _ w: AFWrite, asked: Bool, cause: Error) -> AFNotSaved {
        let login = UnsavedLogins.keep(session: s, vaultId: w.vault, itemId: w.id, json: w.json, before: w.base, asked: asked)
        return AFNotSaved(cause: cause, vault: w.vault, login: login)
    }

    /// Save tapped in the item form (`AFEditorHost.editorSave`), before anything is written: seals the login as typed, then asks the
    /// server's list (still on its way since the form opened) whether the vault has changed. `.go`: write it as it is. `.stop`: leave
    /// the sheet to show the question about the login that has this user name now, the kept password, or that it was closed.
    /// `.saved`: this very password is in the vault already (or a waiting login for it); the sheet says Saved, nothing is written.
    private func formGate(_ req: AFSaveRequest, _ s: PassSession, _ w: AFWrite, _ d: Draft) async -> AFEditorGate {
        let names = d.fields.map(\.name), kinds = d.fields.map(\.kind)
        let user = CredentialFields.userIndex(names: names, kinds: kinds).map { d.fields[$0].value } ?? ""
        let password = CredentialFields.passwordIndex(names: names, kinds: kinds, type: d.type).map { d.fields[$0].value } ?? ""
        var r = req; r.user = user; r.password = password
        if sentUser == nil { sentUser = saveRequest?.user }
        saveRequest = r
        let more = !d.notes.isEmpty || !d.totp.isEmpty || d.fields.contains { $0.slot == nil && !$0.value.isEmpty }
        typed = nil
        tapped = true
        let before = ahead
        let sealed: (login: String, added: Set<String>)? = await Task.detached(priority: .userInitiated) {
            let had = UnsavedLogins.ids()
            guard let login = UnsavedLogins.keep(session: s, vaultId: w.vault, itemId: w.id, json: w.json, before: w.base, asked: true) else { return nil }
            return (login, UnsavedLogins.ids().subtracting(had))
        }.value
        guard let sealed else { return .go }   // `tapped` stays: the password sealed at the start is the one that waits then (as in `hold`)
        tapped = false
        if ahead == nil, let before { UnsavedLogins.forget(before.id) }   // closed while this one was sealed: one entry is enough
        guard openSession === s, !ended else { return .stop }
        switch await serverWord() {
        case .known: return .go
        case .closed: return .stop
        case .silent(let e):
            markSaved(user: r.user, vault: w.vault, id: sealed.login)
            failSave(AFNotSaved(cause: e, vault: w.vault, login: sealed.login), password: r.password)
            return .stop
        case .news:
            let dec = decide(r)
            switch dec.choice {
            // The person already said "new" about this very login: the form is written as it stands. Another login that turned up is asked.
            case .confirm(let t) where wantsNew && Self.isSame(t, saveTarget):
                return .go
            case .pick(let list) where wantsNew && list.contains(where: { Self.isSame($0, saveTarget) }):
                return .go
            case .done:
                let login = Self.savedLogin(matches: dec.matches, user: r.user, password: r.password, remembered: dec.earlier?.login)
                if more {   // the login has the password, not the rest of the form: that goes into it
                    guard let login, !login.readOnly else { return .go }
                    sealed.added.forEach(UnsavedLogins.forget)
                    typed = (d, w.json)
                    temporary = nil; saveTarget = login; saveStep = .confirm; phase = .ready; overWaiting = false
                    Task { await updateSaved() }
                    return .stop
                }
                sealed.added.forEach(UnsavedLogins.forget)
                showStored(login, r)
                return .saved
            case .confirm(let t):
                if more { typed = (d, w.json) }
                sealed.added.forEach(UnsavedLogins.forget)
                temporary = dec.earlier.flatMap { $0.login.user.isEmpty ? $0.login : nil }
                saveTarget = t; saveStep = .confirm; phase = .ready; overWaiting = false
                return .stop
            case .pick(let list):
                if more { typed = (d, w.json) }
                sealed.added.forEach(UnsavedLogins.forget)
                saveCandidates = list; saveTarget = list.first; saveStep = .pick; phase = .ready; overWaiting = false
                return .stop
            case .fillUser(let t):
                if more { typed = (d, w.json) }
                sealed.added.forEach(UnsavedLogins.forget)
                fillUser(t, req: r)
                return .stop
            case .new:
                return .go
            }
        }
    }

    /// Runs once the vault is open: what `decide` says is asked, written or shown as saved.
    private func resolveSave(_ req: AFSaveRequest) {
        let (choice, matches, earlier) = decide(req)
        overWaiting = false; tapped = false
        if let e = earlier, e.asked { showStored(e.login, req); return }
        temporary = earlier.flatMap { $0.login.user.isEmpty ? $0.login : nil }
        switch choice {
        case .new:
            // The login this sign-up was saved as has another user name by now: the person is not asked a second time.
            if !req.interactive || earlier != nil { saveNew(unclaimed(req, matches)) } else { startNew(req) }
        case .done: showStored(Self.savedLogin(matches: matches, user: req.user, password: req.password, remembered: earlier?.login), req)
        case .fillUser(let t): fillUser(t, req: req)
        case .confirm(let t): saveTarget = t; saveStep = .confirm
        case .pick(let list): saveCandidates = list; saveTarget = list.first; saveStep = .pick
        }
    }

    /// The vault holds the form's password already.
    private func showStored(_ login: AFItem?, _ req: AFSaveRequest) {
        if asksOverWaiting(login, req) { return }
        guard req.interactive, let t = login, let s = openSession else { showDone(login); return }
        let pg = page, app = pg.host.isEmpty ? app : nil
        afterSave(s, vault: t.vaultId, id: t.id, page: pg, app: app)
        showDone(t)
    }

    /// Another password than the form's still waits for that login (`UnsavedLogins`) and would be filled: the person is asked which
    /// is right, and Update makes the form's the newest.
    private func asksOverWaiting(_ login: AFItem?, _ req: AFSaveRequest) -> Bool {
        guard req.interactive, let t = login, !t.readOnly, let s = openSession,
              let waits = UnsavedLogins.waiting(session: s, vaultId: t.vaultId, login: t.id).last?.item.password, waits != req.password else { return false }
        // The nameless login this sign-up was saved in can be the one asked about: Update must not put it in the trash then.
        if temporary?.id == t.id { temporary = nil }
        saveTarget = t; saveStep = .confirm; phase = .ready
        overWaiting = true
        return true
    }

    /// A generated password for a user name the site already has a login for, in the vault or still waiting to be saved: saved
    /// without the name, so there are never two logins with it. The submit that follows says whose it is.
    private func unclaimed(_ req: AFSaveRequest, _ matches: [AFItem]) -> AFSaveRequest {
        func isUser(_ name: String) -> Bool { name.caseInsensitiveCompare(req.user) == .orderedSame }
        guard !req.interactive, matches.contains(where: { !$0.readOnly && isUser($0.user) })
                || openSession.map({ UnsavedLogins.list(session: $0).contains { isHere($0) && isUser($0.item.username ?? "") } }) == true else { return req }
        var r = req; r.user = ""
        return r
    }

    /// Where an earlier request of this sign-up was saved: the just-saved marker (every save, 10 minutes), else the
    /// generated-password ledger (websites only, an hour). Only a hint: `earlierSave` looks at the login itself.
    /// The login's id alone: a flush can have put it in another vault than the one it was kept for.
    /// `asked`: this very request was answered by the person already (iOS's second one).
    private func saveHint(_ req: AFSaveRequest) -> (id: String, asked: Bool)? {
        if let m = SaveMarker.saved(origin: req.origin, password: req.password, user: req.user), !m.id.isEmpty {
            // A login that was saved with a user name is not claimed for another one: the normal rules decide then.
            if m.named, !m.same, !m.unasked { return nil }
            return (m.id, m.same && !m.unasked)
        }
        return GeneratedLedger.recall(page: page, password: req.password).map { ($0.id, false) }
    }

    /// The hinted login, when the vault still has it and it still holds this password.
    private func earlierSave(_ req: AFSaveRequest) -> (login: AFItem, asked: Bool)? {
        guard let h = saveHint(req),
              let r = all.first(where: { $0.id == h.id && $0.password == req.password && !$0.readOnly }) else { return nil }
        return (r, h.asked)
    }

    /// The login `saveChoice` answered `.done` for: the one that holds this password already.
    nonisolated static func savedLogin(matches: [AFItem], user: String, password: String, remembered: AFItem?) -> AFItem? {
        matches.first { $0.password == password && !$0.user.isEmpty && $0.user.caseInsensitiveCompare(user) == .orderedSame }
            ?? remembered ?? matches.first { $0.password == password && user.isEmpty }
    }

    /// The vault holds this password already (looked at just now): nothing to write, the person sees Saved with that login.
    private func showDone(_ login: AFItem?) {
        showSaved(title: login?.title ?? "", user: login?.user ?? saveRequest?.user ?? "", vault: login?.vaultId ?? "", id: login?.id ?? "")
    }

    /// The user name a stored item holds ("" when none), by any client's name for the field.
    nonisolated private static func userName(of item: [String: Any]) -> String {
        let fields = item["fields"] as? [[String: Any]] ?? []
        let names = fields.map { $0["name"] as? String ?? "" }, kinds = fields.map { $0["kind"] as? String ?? "" }
        return CredentialFields.userIndex(names: names, kinds: kinds).flatMap { fields[$0]["value"] as? String } ?? ""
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
        guard let req = saveRequest, var target = saveTarget, let s = openSession, !saving else { return }
        saving = true
        let pg = page, app = pg.host.isEmpty ? app : nil
        var held: Set<String> = [], silence: Error?, isGone = false
        if saveServer != nil {
            let t = target
            held = await hold(s, asked: true) {
                try Self.change(s, t, password: req.password, website: pg, username: t.user.isEmpty && !req.user.isEmpty ? req.user : nil, copy: true)
            }
            guard openSession === s else { saving = false; return }   // closed: it waits on this iPhone
        }
        switch await serverWord() {
        case .known: break
        case .closed: saving = false; return
        case .silent(let e): silence = e
        case .news:
            let d = decide(req)
            if case .done = d.choice, !overWaiting {   // another device saved this very password meanwhile
                held.forEach(UnsavedLogins.forget)
                saving = false
                showStored(Self.savedLogin(matches: d.matches, user: req.user, password: req.password, remembered: d.earlier?.login), req)
                return
            }
            let now = all.first { Self.isSame($0, target) }
            if let now, target.user.isEmpty || now.user.caseInsensitiveCompare(target.user) == .orderedSame { target = now }
            else if case .new = d.choice { isGone = true }
            else {   // the user name is in another login by now: that one is asked about
                held.forEach(UnsavedLogins.forget)
                saving = false
                resolveSave(req)
                return
            }
        }
        let temporary = temporary.flatMap { t in all.contains { Self.isSame($0, t) } ? t : nil }
        let vaults = savingVaults.isEmpty ? nil : savingVaults, silent = silence, asNew = isGone, old = target, typed = typed?.json
        // The question can be about a login that has no user name yet: it gets the form's.
        let user = asNew || old.user.isEmpty ? req.user : old.user
        let result: Result<String, Error> = await Task.detached(priority: .userInitiated) {
            Result {
                // The login was deleted meanwhile, or got another user name: the password is a new login then.
                let changed = asNew ? nil : try Self.change(s, old, password: req.password, website: pg,
                                                            username: old.user.isEmpty && !user.isEmpty ? user : nil, typed: typed, copy: silent != nil)
                let w = try changed ?? Self.newLogin(s, req: req, page: pg, app: app, vaults: vaults)
                if let silent { throw Self.waiting(s, w, asked: true, cause: silent) }
                let id = try w.saveOrKeep(s)
                if let temporary { Self.dropTemporary(s, temporary) }
                return id
            }
        }.value
        switch result {
        case .success(let id):
            if asNew { held.forEach(UnsavedLogins.forget) }   // they were for the login that is gone
            markSaved(user: user, vault: target.vaultId, id: id)
            GeneratedLedger.forget(page: pg, password: req.password)
            afterSave(s, vault: target.vaultId, id: id, page: pg, app: app, changed: true)   // the login may have a new website, and the temporary one is gone
            saving = false
            showSaved(title: target.title, user: user, vault: target.vaultId, id: id)
        case .failure(let e):
            if asNew, (e as? AFNotSaved)?.kept == true { held.forEach(UnsavedLogins.forget) }
            saving = false; failSave(e)
        }
    }

    /// The password is in the login it belongs to now: the nameless one it was first saved as goes to the trash, unless it
    /// got a user name or a passkey meanwhile. A failure only leaves it there.
    nonisolated private static func dropTemporary(_ s: PassSession, _ t: AFItem) {
        guard let c = try? EditorStore.storedCopy(session: s, vaultId: t.vaultId, itemId: t.id),
              !(c.raw["trashed"] is NSNumber), (c.raw["passkeys"] as? [Any] ?? []).isEmpty else { return }
        let fields = c.raw["fields"] as? [[String: Any]] ?? []
        let names = fields.map { $0["name"] as? String ?? "" }, kinds = fields.map { $0["kind"] as? String ?? "" }
        if let i = CredentialFields.userIndex(names: names, kinds: kinds), !((fields[i]["value"] as? String) ?? "").isEmpty { return }
        guard (try? s.trashItem(vaultId: t.vaultId, itemId: t.id, baseRevision: c.revision)) != nil else { return }
        ItemCache.drop(vaultId: t.vaultId, itemId: t.id)
    }

    /// The other answer to the question: the password is a login of its own. It is one already when this sign-up was saved before.
    func saveAsNew() {
        guard let req = saveRequest, !saving else { return }
        wantsNew = true
        guard let t = temporary else { startNew(req); return }
        if !req.user.isEmpty { markSaved(user: "", vault: t.vaultId, id: t.id); fillUser(t, req: req); return }
        saving = true
        Task {
            let word = await serverWord()
            saving = false
            if case .closed = word { return }
            // The login it was saved as was deleted on another device: a new one then.
            guard all.contains(where: { Self.isSame($0, t) && $0.password == req.password }) else { temporary = nil; startNew(req); return }
            markSaved(user: "", vault: t.vaultId, id: t.id)
            showStored(t, req)
        }
    }

    /// What follows a save (`afterSave`) while the sheet says "Saved", and when it began.
    private var afterWork: (task: Task<Void, Never>, since: Date)?

    /// The Saved moment closed (AFSaveBody.saved): lock, then end the request as saved. iOS may stop the extension after that, so
    /// the work that follows the save gets until 3 seconds after its start.
    func endSave() {
        guard !ended else { return }
        ended = true
        openSession?.lock(); openSession = nil
        guard let work = afterWork else { completeSave?(); return }
        afterWork = nil
        Task {
            let left = 3 - Date().timeIntervalSince(work.since)
            if left > 0 { await Self.settled(work.task, atMost: left) }
            completeSave?()
        }
    }

    /// Called as soon as the login is in the vault, or kept to go there, so the next request of this sign-up finds it.
    /// `user`: the user name the login holds, "" when it has none yet (141).
    private func markSaved(user: String, vault: String, id: String) {
        guard let r = saveRequest else { return }
        SaveMarker.mark(origin: r.origin, password: r.password, user: user, asked: sentUser ?? r.user, unasked: !r.interactive, vault: vault, id: id)
    }

    /// Every save request that ends as saved ends here, also one that asks nothing (generated password filled) and one that found
    /// the password saved already (141): the vault is locked, the person sees "Saved" with the entry, and the sheet closes by
    /// itself, which ends the request. No title: what a new login of this request is called.
    private func showSaved(title: String, user: String, vault: String, id: String) {
        guard !ended else { return }   // cancelled while the save ran
        if let a = ahead { ahead = nil; UnsavedLogins.forget(a.id) }   // the save itself put the password where it belongs
        openSession?.lock(); openSession = nil
        let name = title.isEmpty ? Self.newLoginTitle(title: saveRequest?.title, page: page, app: app) : title
        savedEntry = AFItem(id: id.isEmpty ? "saved" : id, title: name, user: user, password: "", urls: [], vaultId: vault, hasCode: false)
        saveStep = .saved
        phase = .ready
    }

    /// The saved generated login gets the submitted user name (and the page's website when it has none); the password stays.
    private func fillUser(_ target: AFItem, req: AFSaveRequest) {
        guard !asksOverWaiting(target, req), let s = openSession else { return }
        phase = .loading
        let pg = page, app = pg.host.isEmpty ? app : nil
        Task {
            var held: Set<String> = [], silence: Error?
            if saveServer != nil {
                held = await hold(s, asked: req.interactive) { try Self.change(s, target, password: req.password, website: pg, username: req.user, copy: true) }
                guard openSession === s else { return }   // closed: it waits on this iPhone
            }
            switch await serverWord() {
            case .known: break
            case .closed: return
            case .silent(let e): silence = e
            case .news:
                let d = decide(req)
                var isDone = false
                if case .done = d.choice { isDone = true }
                if isDone || !all.contains(where: { Self.isSame($0, target) && $0.user.isEmpty && $0.password == req.password }) {
                    held.forEach(UnsavedLogins.forget)
                    phase = .ready
                    resolveSave(req)
                    return
                }
            }
            let silent = silence, typed = typed?.json
            // The login was deleted or trashed meanwhile, or got another user name in Pass (never overwritten): the sign-up is
            // saved as a new login instead. Else its title and id.
            let result: Result<(title: String, id: String)?, Error> = await Task.detached(priority: .userInitiated) {
                Result {
                    try Self.change(s, target, password: req.password, website: pg, username: req.user, typed: typed, copy: silent != nil).map { w -> (title: String, id: String) in
                        if let silent { throw Self.waiting(s, w, asked: req.interactive, cause: silent) }
                        return (w.title, try w.saveOrKeep(s, asked: req.interactive))
                    }
                }
            }.value
            switch result {
            case .success(nil):
                held.forEach(UnsavedLogins.forget)
                GeneratedLedger.forget(page: pg, password: req.password)
                saveNew(req)
            case .success(let (title, id)?):
                markSaved(user: req.user, vault: target.vaultId, id: id)
                GeneratedLedger.forget(page: pg, password: req.password)
                afterSave(s, vault: target.vaultId, id: id, page: pg, app: app, used: req.interactive, changed: true)
                showSaved(title: title, user: req.user, vault: target.vaultId, id: id)
            case .failure(let e): failSave(e)
            }
        }
    }

    /// 106: a new login opens the whole item form, prefilled, in the vault last saved to; Save there writes it. A request that
    /// must not ask (generated password filled) is written at once.
    private func startNew(_ req: AFSaveRequest) {
        guard req.interactive else { saveNew(req); return }
        guard let s = openSession else { return }
        let known = savingVaults
        phase = .loading
        let pg = page, app = pg.host.isEmpty ? app : nil
        Task {
            let listed: Result<[VaultInfo], Error>
            if !known.isEmpty {
                listed = .success(LastSaveVault.writable(known))
            } else {
                listed = await Task.detached(priority: .userInitiated) {
                    Result { LastSaveVault.writable(try Decode.vaults(try s.listVaults())) }
                }.value
            }
            guard !ended, openSession === s else { return }   // cancelled while the vaults were read
            switch listed {
            case .failure(let e): failSave(e)
            case .success(let vaults):
                guard !vaults.isEmpty else {
                    failSave(PassFfiError.Failed(message: String(localized: "No vault of your own to save the login in.")))
                    return
                }
                let vault = LastSaveVault.pick(vaults, remembered: LastSaveVault.recall())
                saveForm = AFEditorHost(session: s, vaults: vaults, selected: vault, gate: { [weak self] w, d in
                    guard let self else { return .stop }
                    return await self.formGate(req, s, w, d)
                }, onWritten: { [weak self] w in
                    self?.markSaved(user: w.user, vault: w.vault, id: w.id)
                    self?.afterSave(s, vault: w.vault, id: w.id, page: pg, app: app)
                }, onSaved: { [weak self] w in self?.showSaved(title: w.title, user: w.user, vault: w.vault, id: w.id) },
                   onKept: { [weak self] e, password in self?.failSave(e, password: password) })
                saveDraft = typed?.draft ?? AFSaveDraft.draft(req: req, page: pg, app: app, vaultId: vault, now: Int64(Date().timeIntervalSince1970 * 1000))
                saveStep = .form
                phase = .ready
            }
        }
    }

    /// The login is in the vault: its last use and iOS's own list of logins (QuickType) follow. Nobody waits for them here: `endSave`
    /// gives them a moment. They lock the session when they are done, so nothing else uses it from here on.
    /// `used`: false for a password that was only filled. `changed`: a login the vault had: whoever it was shared with gets the new version.
    private func afterSave(_ s: PassSession, vault: String, id: String, page: SitePage, app: AppPage?, used: Bool = true, changed: Bool = false) {
        openSession = nil
        let after = AfterFill()
        let work = Task.detached(priority: .userInitiated) {
            if used { await Self.recordSave(s, vault: vault, id: id, page: page, app: app) }
            await PasskeyIdentities.sync(session: s)
            if changed { _ = try? s.pushItemShares(vaultId: vault, itemId: id) }
            s.lock()
        }
        after.run { await work.value }
        afterWork = (work, Date())
    }

    /// A login just saved, updated or submitted comes first for its site in the list, and its QuickType rank goes up (called before the identities
    /// are written). Its password was in this page's form, so that is recorded as its last use. Another login filled here a moment ago
    /// loses its 3 minutes on top.
    nonisolated private static func recordSave(_ s: PassSession, vault: String, id: String, page: SitePage, app: AppPage?) async {
        guard !page.host.isEmpty || app != nil else { return }
        if !page.host.isEmpty, let last = LastFill.current(host: page.host), last.itemId != id || last.vaultId != vault {
            LastFill.clear()
            await RankBoost.lower()
        }
        await Task.detached(priority: .userInitiated) {
            var use = LoginUsage(vaultId: vault)
            if let app { use.record(itemId: id, app: app) } else { use.record(itemId: id, page: page) }
            use.save(session: s, vaultId: vault)
        }.value
    }

    private func saveNew(_ req: AFSaveRequest) {
        guard let s = openSession else { return }
        let vaults = savingVaults.isEmpty ? nil : savingVaults
        phase = .loading
        let pg = page, app = pg.host.isEmpty ? app : nil
        Task {
            var silence: Error?
            switch await serverWord() {
            case .known: break
            case .closed: return
            case .silent(let e): silence = e
            case .news: phase = .ready; resolveSave(saveRequest ?? req); return
            }
            let silent = silence
            let result: Result<AFWritten, Error> = await Task.detached(priority: .userInitiated) {
                Result {
                    let w = try Self.newLogin(s, req: req, page: pg, app: app, vaults: vaults)
                    if let silent { throw Self.waiting(s, w, asked: req.interactive, cause: silent) }
                    return AFWritten(vault: w.vault, id: try w.saveOrKeep(s, asked: req.interactive), title: w.title, user: req.user)
                }
            }.value
            switch result {
            case .success(let w):
                markSaved(user: w.user, vault: w.vault, id: w.id)
                // A generated password was only filled: the submit records its use, and it may never come.
                afterSave(s, vault: w.vault, id: w.id, page: pg, app: app, used: req.interactive)
                showSaved(title: w.title, user: w.user, vault: w.vault, id: w.id)
            case .failure(let e):
                // A flush writes it under that id: the submit then finds it as this sign-up's own login.
                if let e = e as? AFNotSaved, let id = e.login { markSaved(user: req.user, vault: e.vault, id: id) }
                failSave(e)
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
            let result: Result<AFWritten, Error> = await Task.detached(priority: .userInitiated) {
                Result {
                    let w = try Self.newLogin(s, req: req, page: pg)
                    try w.save(s)
                    // A password Pass generated is remembered for this origin: a later write of it updates this login.
                    GeneratedLedger.remember(page: pg, password: password, vault: w.vault, id: w.id)
                    return AFWritten(vault: w.vault, id: w.id, title: w.title, user: req.user)
                }
            }.value
            savingGenerated = false
            switch result {
            case .success(let w):
                // The submit that follows is this same sign-up: it finds this login and adds the user name.
                SaveMarker.mark(origin: pg.origin, password: password, user: w.user, unasked: true, vault: w.vault, id: w.id)
                finishing = true
                openSession = nil
                let after = AfterFill()
                if !ended { pick("", password) }   // cancelled while it was saved: iOS was told already
                after.run { await PasskeyIdentities.sync(session: s); s.lock() }   // no use yet: the submit records it
            case .failure(let e):
                s.lock(); openSession = nil
                phase = .error(AppModelMessage.text(e))
            }
        }
    }

    /// The save a generated password makes: no user name yet, titled after the site.
    nonisolated static func generatedRequest(_ password: String) -> AFSaveRequest { AFSaveRequest(user: "", password: password, title: nil) }

    /// `password`: what the form held, when it is not the request's.
    private func failSave(_ e: Error, password: String = "") {
        openSession?.lock(); openSession = nil
        saveFailed = true
        saveKept = (e as? AFNotSaved)?.kept == true
        if let a = ahead {
            ahead = nil
            if saveKept || (e as? AFNotSaved)?.erased == true { UnsavedLogins.forget(a.id) }
            else {
                UnsavedLogins.release(a.id)
                saveKept = true
                markSaved(user: saveRequest?.user ?? "", vault: a.vault, id: a.login)
            }
        }
        if isLocal, !localExists(storage: GroupStorage.shared) { isLocal = false }   // the vault is in the account now: Try again opens that
        formPassword = password.isEmpty ? nil : password
        if saveKept {
            let cause = AppModelMessage.keptCause((e as? AFNotSaved)?.cause ?? e)
            keptCause = cause
            let own = UnsavedLogins.needsOwnVault
            let what: String, why: String
            if isLocal {
                what = String(localized: "Your password is kept on this \(BBDevice.word). When you open Pass, it tries again to save the password to your vault.")
                why = String(localized: "Something went wrong this time.")
            } else {
                switch cause {
                case .signedOut:
                    what = own ? String(localized: "Your password is kept on this \(BBDevice.word). Open Pass and sign in again with the same account. It then tries again to save the password to your vault.")
                               : String(localized: "Your password is kept on this \(BBDevice.word). Open Pass and sign in again with the same account. It then saves the password to your vault by itself.")
                    why = String(localized: "You were signed out.")
                case .plan:
                    what = own ? String(localized: "Your password is kept on this \(BBDevice.word). AutoFill can still fill it here. To save it to your vault, choose a plan in Pass. The next time you open Pass, it tries again to save the password.")
                               : String(localized: "Your password is kept on this \(BBDevice.word). AutoFill can still fill it here. To save it to your vault, choose a plan in Pass. The next time you open Pass, it saves the password by itself.")
                    why = String(localized: "Your account has no active Beebeeb plan.")
                case .offline:
                    what = own ? String(localized: "Your password is kept on this \(BBDevice.word). When you have internet again, open Pass. It then tries again to save the password to your vault.")
                               : String(localized: "Your password is kept on this \(BBDevice.word). When you have internet again, open Pass. It then saves the password to your vault by itself.")
                    why = String(localized: "Pass can't reach your vault right now.")
                case .other:
                    what = String(localized: "Your password is kept on this \(BBDevice.word). When you open Pass with internet, it tries again to save the password to your vault.")
                    why = String(localized: "Something went wrong this time.")
                }
            }
            let suffix = own ? " " + String(localized: "To save it, Pass may need a vault that you don't share. Make one in Pass.") : ""
            phase = .error(what + suffix + "\n\n" + why)
        } else {
            keptCause = nil
            let why = AppModelMessage.text((e as? AFNotSaved)?.cause ?? e)
            let what = String(localized: "The password is not saved. Copy it now, so you don't lose it.")
            phase = .error(why + "\n\n" + what)
        }
    }

    /// A vault that did not open: an ended plan with nothing to fill says so in its own words.
    private func failOpen(_ e: Error) {
        nothingHere = AppModelMessage.isPlanEnded(e)
        phase = .error(nothingHere ? AppModelMessage.nothingHere : AppModelMessage.text(e))
    }

    nonisolated private static var goneError: PassFfiError { .Failed(message: String(localized: "This login is no longer in your vault.")) }

    /// The login as the vault has it with its new password (nil: as it is), user name (nil: as it is) and `website` added when it has
    /// none for that host. nil: the login is gone, or it has another user name by now (never overwritten). `copy`: as the copy on
    /// this iPhone has it, no request.
    nonisolated private static func change(_ s: PassSession, _ target: AFItem, password: String? = nil, website: SitePage, username: String? = nil, typed: String? = nil, copy: Bool = false) throws -> AFWrite? {
        let found: ItemCache.Row?
        if copy {
            found = try ItemCache.sealed(vaultId: target.vaultId, itemId: target.id)
                .map { ItemCache.Row(id: target.id, deleted: false, json: try ItemCache.open(session: s, $0)) }
        } else { found = try ItemCache.row(session: s, vaultId: target.vaultId, itemId: target.id) }
        guard let row = found, let stored = row.json,
              var item = try JSONSerialization.jsonObject(with: Data(stored.utf8)) as? [String: Any] else { return nil }
        if let username {
            let has = userName(of: item)
            guard has.isEmpty || has.caseInsensitiveCompare(username) == .orderedSame else { return nil }
        }
        var fields = item["fields"] as? [[String: Any]] ?? []
        let names = fields.map { $0["name"] as? String ?? "" }, kinds = fields.map { $0["kind"] as? String ?? "" }
        // The item's own fields (any client's name for them: CredentialFields), their names and ids kept.
        if let username {
            if let i = CredentialFields.userIndex(names: names, kinds: kinds) { fields[i]["value"] = username }
            else { fields.append(["id": newId(), "name": "username", "kind": "text", "value": username]) }
        }
        if let password {
            if let i = CredentialFields.passwordIndex(names: names, kinds: kinds, type: item["type"] as? String ?? "login") { fields[i]["value"] = password }
            else { fields.append(["id": newId(), "name": "password", "kind": "hidden", "value": password]) }
        }
        item["fields"] = fields
        if let typed { UnsavedLogins.add(typed, to: &item) }
        if !website.host.isEmpty {
            let urls = item["urls"] as? [String] ?? [], added = website.addingHost(to: urls)
            if added != urls { item["urls"] = added }
        }
        // Always newer than the form it replaces, also when the other device's clock is ahead: the newest one wins a merge.
        item["updated"] = max(Int64(Date().timeIntervalSince1970 * 1000), ((item["updated"] as? NSNumber)?.int64Value ?? 0) + 1)
        guard let j = PasskeyModel.json(item) else { throw PassFfiError.Failed(message: String(localized: "Something went wrong.")) }
        return AFWrite(vault: target.vaultId, id: target.id, title: item["title"] as? String ?? "", json: j, base: stored, revision: row.revision)
    }

    /// Title: the request's own, else the registrable domain. Website: the page (host and path; scheme and port too when
    /// they are not https on 443, so a plain-http LAN login stays exact for its page). No page (an untrusted identifier): none.
    nonisolated private static func newLogin(_ s: PassSession, req: AFSaveRequest, page: SitePage, app: AppPage? = nil, vaults: [VaultInfo]? = nil) throws -> AFWrite {
        let owned: VaultInfo?
        if let vaults { owned = vaults.first { $0.role == "owner" } }
        else { owned = try Decode.ownedVault(try s.listVaults()) }
        guard let vault = owned else {
            throw PassFfiError.Failed(message: String(localized: "No vault of your own to save the login in."))
        }
        let item = newLoginItem(req: req, page: page, app: app, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard let j = PasskeyModel.json(item) else { throw PassFfiError.Failed(message: String(localized: "Something went wrong.")) }
        return AFWrite(vault: vault.id, id: newId(), title: item["title"] as? String ?? "", json: j)
    }

    /// The request's own title, else the site, else the app's name, else "Login".
    nonisolated static func newLoginTitle(title: String?, page: SitePage, app: AppPage?) -> String {
        if let title { return title }
        let site = Site.registrableDomain(page.host) ?? page.host
        if !site.isEmpty { return site }
        return app.map { $0.name.isEmpty ? String(localized: "Login") : $0.name } ?? String(localized: "Login")
    }

    /// `app`: a login saved from an app with no website: its App ID goes into `apps` (never `urls`); the title is the request's,
    /// else the app's name, else "Login".
    nonisolated static func newLoginItem(req: AFSaveRequest, page: SitePage, app: AppPage? = nil, now: Int64) -> [String: Any] {
        let raw: [String: Any] = [
            "v": 2, "type": "login", "title": newLoginTitle(title: req.title, page: page, app: app),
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
        guard !ended else { return }
        ended = true
        dropAhead()
        let open = openSession; openSession = nil
        // A read or a save may still hold the session: Cancel does not wait for it, and iOS lets the extension run until it is locked.
        if let open { AfterFill().run { open.lock() } }
        dropUnlocked()
        cancel()
    }

    /// The password sealed before the vault list was asked (`keepAhead`): until the save ends only this sheet knows it.
    private var ahead: UnsavedLogins.Ahead?
    /// Seals the new login of this save request under a key it may become, before the vault list is asked. Nil without a
    /// password, or with no key or seal.
    nonisolated private static func sealAhead(_ s: PassSession, _ req: AFSaveRequest, page: SitePage, app: AppPage?) -> UnsavedLogins.Ahead? {
        guard !req.password.isEmpty else { return nil }
        let item = newLoginItem(req: req, page: page, app: app, now: Int64(Date().timeIntervalSince1970 * 1000))
        guard let json = PasskeyModel.json(item) else { return nil }
        return UnsavedLogins.keepAhead(session: s, json: json, asked: req.interactive, vault: VaultRowsCache.ownVault(s, first: LastSaveVault.recall()))
    }
    /// The sheet went away: what iOS already filled (it is in use) waits as an ordinary entry; else it is forgotten.
    func dropAhead() {
        guard let a = ahead else { return }
        ahead = nil
        if a.kept || tapped || saveRequest?.interactive == false { UnsavedLogins.release(a.id) } else { UnsavedLogins.drop(a) }
    }

    /// F6: locks the open session and lets go of every login read from it (an error, a dismissed sheet, Cancel).
    /// Idempotent; a pick that already handed its session to `finish` is not touched.
    func dropUnlocked() {
        unlockGuard.drop()
        openSession?.lock(); openSession = nil
        if !all.isEmpty { all = [] }
        if !usages.isEmpty { usages = [] }
        saveCandidates = []; saveTarget = nil; saveForm = nil; saveDraft = nil; temporary = nil; unsaved = []
        fillTotp = nil; addSitePrompt = nil; addSiteFailed = nil
        textItem = nil; textOptions = []
    }

    // MARK: unlock

    func start() async {
        saveFailed = false; saveKept = false; keptCause = nil; formPassword = nil; itemError = false; nothingHere = false
        saving = false; asksServer = false
        if isLocal { await startLocal(); return }
        if isLinked { readAhead(); await unlockLinked(); return }
        if !signedIn { phase = .error(String(localized: "Open Pass and sign in first.")); return }
        readAhead()
        if hasFaceId { await unlockWithFaceId() } else { noSecret = true; phase = .handOver }
    }

    /// The one login (or its code) this request names; nil for a request that shows a list.
    private var named: OneItem.Ref? { mode == .passwords || mode == .codes ? OneItem.Ref(record: wantedRecord) : nil }
    /// Its sealed copy, read from the file while Face ID runs (ciphertext, no key).
    private var copyAhead: Task<ItemCache.Sealed?, Never>?

    private func readAhead() {
        guard copyAhead == nil, let named else { return }
        copyAhead = Task.detached(priority: .userInitiated) { ItemCache.sealed(vaultId: named.vault, itemId: named.id) }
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
        phase = .error(String(localized: "Pass couldn't read the vault on this \(BBDevice.word), so nothing was filled. Open Pass to check it, then try again."))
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
        guard !ended else { return }   // cancelled while Face ID was asked
        let f = fetch, keep = keep, named = named, code = mode == .codes
        let since = unlockGuard.begin()
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            var opened: PassSession?
            do {
                let s = try PassSession.localOpenSecret(storage: GroupStorage.shared, fetch: f,
                                                        credential: Self.localFaceCredential, secret: secret)
                opened = s
                if let named, case .item(let json) = OneItem.local(s, named),
                   let row = Self.namedRow(json, named, code: code, kept: UnsavedLogins.waiting(session: s, vaultId: named.vault, login: named.id)) {
                    return .success(Loaded(items: [], usages: [], session: s, one: row))
                }
                UnsavedLogins.flush(session: s)
                return .success(Loaded(items: try Self.logins(s, keep: keep, cached: false).items, usages: try Self.loadUsages(s), session: s,
                                       unsaved: UnsavedLogins.list(session: s)))
            } catch { opened?.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { phase = .locked; return }
            if let one = l.one { fillNamed(one, l); return }
            load(l)
        case .failure:
            localFaceIdGone = true; phase = .handOver   // the secret no longer opens the vault: the app unlocks it
        }
    }

    /// "Use a password instead" from the passkey sheet (PI-09i): the vault that sheet opened is read here as an unlock
    /// would (`cached`: an account's sealed copies, then the changes after them), and this sheet owns it from now on.
    /// `handed`: what that session asks the server with; it knows the token.
    /// `server`: a second session of the account, for a save that asks from the copies (`saveQuestion`).
    func adopt(_ s: PassSession?, fetch handed: FillFetch? = nil, cached: Bool, server: PassSession? = nil) async {
        guard let s else { await start(); return }
        let f = handed ?? fetch, keep = keep, saving = mode == .save
        let since = unlockGuard.begin()
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            do {
                if saving, cached {
                    if let server, let l = try Self.saveQuestion(s, fetch: f, keep: keep, over: { server }) { return .success(l) }
                    let l = try Self.saveList(s, fetch: f, keep: keep)
                    return .success(Loaded(items: l.items, usages: [], session: s, cached: true, vaults: l.vaults))
                }
                let copies = VaultRowsCache.mine(ItemCache.vaults())
                if copies.isEmpty { f.askIfEnded(s) }
                let l = try Self.logins(s, keep: keep, cached: cached)
                return .success(Loaded(items: l.items, usages: try Self.loadUsages(s), session: s, since: l.since, cached: cached,
                                       unsaved: UnsavedLogins.list(session: s), usesKnown: !cached || (VaultRowsCache.save(from: s) && f.planState != .offline)))
            } catch { s.lock(); return .failure(error) }
        }.value
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { l.server?.end(); phase = .locked; return }
            if cached, !saving, f.planState != .offline {
                let news = OneItem.Answer<News>()
                DispatchQueue.global(qos: .userInitiated).async { news.set(Result { try Self.news(l.session, fetch: f, keep: keep) }) }
                changes = Task { await take(news, session: l.session) }
            }
            load(l)
        case .failure(let e): failOpen(e)
        }
    }

    /// Set when Face ID matched; `load` logs the milliseconds to the ready list (the launch measurement, nothing else is logged).
    private var faceIdMatchedAt: Date?
    static let textLog = Logger(subsystem: "io.beebeeb.pass.autofill", category: "text-insert")
    private static let timing = Logger(subsystem: "io.beebeeb.pass.timing", category: "autofill-faceid")

    private func load(_ l: Loaded) {
        usesKnown = l.whole; unsaved = l.unsaved; canWrite = isLocal || PassKnown.canWrite
        savingVaults = l.vaults
        all = l.items; usages = l.usages; rebuildIfStale(); openSession = l.session; readsCache = l.cached; refreshed = []
        phase = .ready
        if let t = faceIdMatchedAt { faceIdMatchedAt = nil; 
            #if DEBUG
            Self.timing.notice("faceid_to_rows_ms=\(Int(Date().timeIntervalSince(t) * 1000)) items=\(l.items.count)")
            #endif
        }
        guard mode == .save, let req = saveRequest else { fillWanted(); return }
        asksServer = false; heeding = false; wantsNew = false; tapped = false; typed = nil
        guard let server = l.server else { resolveSave(req); return }
        saveServer = server
        let asks = asksPerson(req)
        if asks { resolveSave(req) } else { asksServer = true; phase = .loading }
        followServer(req, asked: asks)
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

    /// False: the list came from the copies and the last uses are still on their way, or did not come. Nothing is filled without
    /// a tap then, and no row says when it was last used.
    @Published private(set) var usesKnown = true

    /// One Face ID in total: the unlock was the only confirmation, so a list with exactly one Best Match for this site
    /// (nothing else used here, no passkey row, not "Use a password instead") fills it without a tap. Any other list stays.
    private func fillSoleBestMatch() {
        guard usesKnown, !unsavedHere.contains(where: isWithoutLogin), let r = Self.soleBestMatch(mode: mode, hidePasskeyRow: hidePasskeyRow, host: host,
                                         passkeysHere: !passkeysHere.isEmpty, ranked: ranked, byId: byId, app: app != nil) else { return }
        choose(r)
    }

    /// A waiting password whose login is not in the list (a new one, or its login was deleted): only its own row shows it.
    private func isWithoutLogin(_ u: UnsavedLogins.Entry) -> Bool {
        !u.isUpdate || !all.contains { $0.id == u.login && $0.vaultId == u.vaultId }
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
    /// `one`: the login a request named, read alone; `items` is empty then. `reply`: the pull behind it (account).
    /// `news`: the server's word on a list read from the copies, still to come. `usesKnown`: false when the
    /// server did not answer, so the last uses are missing. `whole`: false in both cases.
    private struct Loaded: @unchecked Sendable {
        var items: [AFItem]; var usages: [LoginUsage]; var session: PassSession; var since: [String: UInt64] = [:]; var cached = false
        var one: VaultItem?; var reply: (OneItem.Reply, ItemCache.Sealed)?; var news: OneItem.Answer<News>?; var fresh: News?
        var unsaved: [UnsavedLogins.Entry] = []
        var usesKnown = true
        /// The vault list read for a save, when the list was made for one.
        var vaults: [VaultInfo] = []
        /// A save whose list came from the copies: the server's answer is still to come, or did not come.
        var server: SaveServer?
        var whole: Bool { news == nil && usesKnown }
    }

    /// What the server has that the copies did not: the vaults of the account, the changed logins and the last uses.
    private struct News: Sendable {
        struct Change: Sendable { let vault: String; let ids: Set<String>; let live: [AFItem]; let kept: Bool }
        var vaults: Set<String>; var changes: [Change]; var usages: [LoginUsage]
    }

    /// The row of a named login: only an item the list would show too (`afItems`).
    /// `code`: a code is asked, so one that has none is left to the list.
    /// `kept`: a password changed here that the vault does not have yet; the newest one is filled. No session here: the pull may hold it.
    nonisolated private static func namedRow(_ json: String, _ ref: OneItem.Ref, code: Bool, kept: [UnsavedLogins.Entry]) -> VaultItem? {
        guard let stored = OneItem.item(json) else { return nil }
        let item = UnsavedLogins.newest(stored, kept)
        guard item.isLoginBearing else { return nil }
        if code, liveCode(secret: item.totp ?? "", now: .now) == nil { return nil }
        return VaultItem(id: ref.id, vaultId: ref.vault, item: item)
    }

    /// Fills the login the request named (in code mode: its current code) with no list.
    private func fillNamed(_ row: VaultItem, _ l: Loaded) {
        wantedRecord = nil
        openSession = l.session
        if let r = Self.afItems([row], keepTotp: true).first {
            if mode == .codes {
                if let c = codeState(r, now: .now) { finish(r, reply: l.reply) { [weak self] in self?.pickCode?(c.code) }; return }
            } else if case .found(let user, let password, let totp) = Self.loginRead(user: row.item.username, password: row.item.password, totp: row.item.totp) {
                fillTotp = Self.codeSecret(totp: totp, urls: r.urls, host: page.host)
                finish(r, reply: l.reply) { [weak self] in self?.fillLogin(user, password) }
                return
            }
        }
        openSession = nil
        Task.detached { l.session.lock() }   // the pull may still hold the session
        itemError = true
        phase = .error(String(localized: "This item has no user name or password to fill. Choose another item."))
    }

    /// The open session's vaults have sealed copies the pick may read (`readLogin`).
    private var readsCache = false
    /// "<vaultId>/<itemId>" of the logins a change touched that is not in the copy: the pick reads those fresh.
    private var refreshed: Set<String> = []
    /// The pull of the changes after the copy; a pick waits for it, at most `OneItem.wait`.
    private var changes: Task<Void, Never>?

    nonisolated private static func loadUsages(_ s: PassSession) throws -> [LoginUsage] {
        try Decode.vaults(try s.listVaults()).map { LoginUsage.load(session: s, vaultId: $0.id) }
    }

    /// Every vault in the list is read fresh at each unlock; `Decode.items` drops trashed and deleted items, and a vault
    /// that was left or revoked is no longer listed, so none of those can show in the sheet.
    /// A vault with a sealed cache (`ItemCache`) is read from it, no pull: `since` gets its revision. With no network a vault that
    /// has none is left out, unless there is nothing at all to show.
    nonisolated private static func logins(_ s: PassSession, keep: AFKeep, cached: Bool = true) throws -> (items: [AFItem], since: [String: UInt64]) {
        var out: [AFItem] = []
        var since: [String: UInt64] = [:]
        let vaults = try Decode.vaults(try s.listVaults())
        if cached { VaultRowsCache.save(from: s) }
        var offline: Error?, read = 0
        for v in vaults {
            // One vault's decoded items at a time: only the sheet's fields leave this scope.
            try autoreleasepool {
                let readOnly = !LastSaveVault.canChange(v)
                if cached, let c = ItemCache.load(session: s, vaultId: v.id) {
                    out += afItems(c.items, keep: keep, sorted: false, readOnly: readOnly); since[v.id] = c.revision
                } else {
                    do {
                        out += afItems(try Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id), keep: keep, sorted: false, readOnly: readOnly)
                    } catch where ItemCache.keepsCopy(error) { offline = error; return }
                    catch where ItemCache.isGone(error) { return }   // that vault is left out, the rest is shown
                }
                read += 1
            }
        }
        if let offline, read == 0 { throw offline }
        out.sort { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        malloc_zone_pressure_relief(nil, 0)   // the decoded vaults are freed: hand their pages back to the system
        return (out, since)
    }

    /// What a save is decided on: every vault as the server has it now (its changes go into the copies first), or with no network
    /// the copies. Logins that are still waiting to be saved go in before that, so a second try finds them. The vault list
    /// read here goes back with the items, so a save does not ask for it again. `live`: only the server's own answer counts, no
    /// network throws. `waited`: only these entries go in, not what the person is saving right now.
    nonisolated private static func saveList(_ s: PassSession, fetch f: FillFetch, keep: AFKeep, live: Bool = false, waited: Set<String>? = nil) throws -> (items: [AFItem], vaults: [VaultInfo]) {
        UnsavedLogins.flush(session: s, only: waited)
        let vaults = try Decode.vaults(try s.listVaults())
        if VaultRowsCache.save(from: s) { UnsavedLogins.learnTravel(vaults, fetch: f, token: f.currentToken) }
        else if live { throw f.silence }
        // The question shows sooner: the vaults are pulled side by side, and the answers are put in the list's order after.
        let lock = NSLock()
        var reads: [Int: [AFItem]] = [:]
        var failure: Error?
        DispatchQueue.concurrentPerform(iterations: vaults.count) { i in
            let v = vaults[i]
            var items: [VaultItem]?
            var failed: Error?
            autoreleasepool {
                do {
                    let p = try ItemCache.pull(session: s, vaultId: v.id, shown: nil, live: live)
                    p.persist()
                    items = p.items
                } catch { failed = error; items = ItemCache.load(session: s, vaultId: v.id)?.items }
            }
            let list = items.map { afItems($0, keep: keep, sorted: false, readOnly: !LastSaveVault.canChange(v)) }
            lock.withLock {
                if let list { reads[i] = list }
                if let failed, failure == nil || ItemCache.isOffline(failed) { failure = failed }
            }
        }
        if let failure, reads.isEmpty || live && ItemCache.isOffline(failure) { throw failure }
        let out = (0..<vaults.count).flatMap { reads[$0] ?? [] }
        return (out, vaults)
    }

    /// The list a save asks its question from: the server's when it answers within `OneItem.wait`, as a pick waits, else the copies,
    /// with the server still being asked (`Loaded.server`). nil: not every vault has a copy that opens here, so only the server can
    /// say it. Throws when the server refuses this device. `open`: a second session, for the server alone.
    nonisolated private static func saveQuestion(_ s: PassSession, fetch f: FillFetch, keep: AFKeep, over open: () throws -> PassSession) throws -> Loaded? {
        guard let rows = VaultRowsCache.rows(), !rows.isEmpty else { return nil }
        let ids = rows.map(\.id), known = Set(ids)
        guard known.isSubset(of: ItemCache.vaults()),
              let vaults = try? f.unlock({ try Decode.vaults(try s.listVaults()) }), Set(vaults.map(\.id)) == known,   // the kept rows, no request
              let net = try? open() else { return nil }
        let waited = UnsavedLogins.ids()
        let server = SaveServer(net: net, read: {
            f.askIfEnded(net)   // somebody may have paid since the refusal
            if f.planState == .offline { throw f.silence }
            let l = try Self.saveList(net, fetch: f, keep: keep, live: true, waited: waited)
            s.setPassState(state: f.planState)
            if Set(l.vaults.map(\.id)) != known { _ = try? s.listVaults() }   // the session that writes learns the new vault's key
            return SaveServer.List(items: l.items, vaults: l.vaults)
        }, why: { f.silence })
        guard let l = copied(s, ids, keep: keep) else { server.end(); return nil }
        var out = Loaded(items: l.items, usages: [], session: s, cached: true, vaults: vaults)
        switch server.value(atMost: OneItem.wait) {
        case .success(let now)?: server.end(); out.items = now.items; out.vaults = now.vaults
        case .failure(let e)? where OneItem.refuses(e): server.end(); throw e
        default: out.server = server
        }
        return out
    }

    /// The same list from the copies alone, no request; nil when one of them does not open on its own.
    nonisolated private static func copied(_ s: PassSession, _ vaults: [String], keep: AFKeep) -> (items: [AFItem], since: [String: UInt64])? {
        var out: [AFItem] = []
        var since: [String: UInt64] = [:]
        let roles = Dictionary((VaultRowsCache.rows() ?? []).map { ($0.id, $0.role) }, uniquingKeysWith: { a, _ in a })
        for v in vaults {
            let ok = autoreleasepool { () -> Bool in
                guard let c = ItemCache.loadAlone(session: s, vaultId: v) else { return false }
                // A role the rows do not know is not marked read-only; one known and not owner, manager or editor is.
                let readOnly = roles[v].map { !["owner", "manager", "editor"].contains($0) } ?? false
                out += afItems(c.items, keep: keep, sorted: false, readOnly: readOnly); since[v] = c.revision
                return true
            }
            if !ok { return nil }
        }
        out.sort { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        malloc_zone_pressure_relief(nil, 0)
        return (out, since)
    }

    /// The vaults the account has now, what changed in each since its copy (written into the copy), and the last uses.
    nonisolated private static func news(_ s: PassSession, fetch f: FillFetch, keep: AFKeep) throws -> News {
        var out = News(vaults: [], changes: [], usages: [])
        let vaults = try Decode.vaults(try s.listVaults())
        // The kept rows answered, not the server: there is no news, and no vault is known to be gone.
        guard VaultRowsCache.save(from: s) else { throw FetchError.Network(message: "offline") }
        UnsavedLogins.learnTravel(vaults, fetch: f, token: f.currentToken)
        if f.planState == .readOnly { f.askIfEnded(s) }
        UnsavedLogins.flush(session: s)
        for v in vaults {
            out.vaults.insert(v.id)
            if let rev = ItemCache.revision(vaultId: v.id) {
                if let json = try? s.pullItems(vaultId: v.id, since: rev), let d = try? ItemCache.rows(json), !d.rows.isEmpty,
                   let live = try? Decode.items(json, vault: v.id) {
                    let kept = ItemCache.apply(session: s, vaultId: v.id, from: rev, reply: json)
                    out.changes.append(.init(vault: v.id, ids: Set(d.rows.map(\.id)), live: afItems(live, keep: keep, sorted: false, readOnly: !LastSaveVault.canChange(v)), kept: kept))
                }
            } else if let p = try? ItemCache.pull(session: s, vaultId: v.id, shown: nil) {   // a vault this iPhone has no copy of yet
                p.persist()
                out.changes.append(.init(vault: v.id, ids: Set(p.items.map(\.id)), live: afItems(p.items, keep: keep, sorted: false, readOnly: !LastSaveVault.canChange(v)), kept: ItemCache.revision(vaultId: v.id) != nil))
            }
            out.usages.append(LoginUsage.load(session: s, vaultId: v.id))
        }
        if f.planState == .offline { throw FetchError.Network(message: PassKnown.code) }   // the pulls were refused: the list on screen stays
        for v in ItemCache.vaults() where !out.vaults.contains(v) {
            if f.planState != .full {   // also when nobody said the state: the vault itself must say that it is gone
                do { _ = try s.pullItemsLive(vaultId: v, since: ItemCache.revision(vaultId: v) ?? 0); continue }
                catch { guard ItemCache.isGone(error) else { continue } }
            }
            ItemCache.forget(vaultId: v)
        }
        return out
    }

    /// `list` with the server's word: vaults that are gone leave, a changed id leaves and its live form comes back.
    nonisolated private static func merged(_ list: [AFItem], _ n: News) -> [AFItem] {
        var out = list.filter { n.vaults.contains($0.vaultId) }
        for d in n.changes { out.removeAll { $0.vaultId == d.vault && d.ids.contains($0.id) }; out += d.live }
        if !n.changes.isEmpty { out.sort { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending } }
        return out
    }

    /// The server's word after the list was shown. No network: the list stays. A refused account closes it.
    private func take(_ news: OneItem.Answer<News>, session shown: PassSession) async {
        let r = await Task.detached(priority: .userInitiated) { news.value(within: 60) }.value
        guard openSession === shown else { return }
        canWrite = isLocal || PassKnown.canWrite
        switch r {
        case .success(let n)?:
            all = Self.merged(all, n); usages = n.usages; usesKnown = true; noteUnkept(n)
            unsaved.removeAll { !UnsavedLogins.isShown($0, vaults: n.vaults) }   // written meanwhile, or hidden by travel mode
        case .failure(let e)? where OneItem.refuses(e):
            openSession = nil
            Task.detached { shown.lock() }
            phase = .error(AppModelMessage.text(e))
        default: break
        }
    }

    /// A change that did not reach the copy: a pick of that login reads it fresh.
    private func noteUnkept(_ n: News) {
        for d in n.changes where !d.kept { for id in d.ids { refreshed.insert("\(d.vault)/\(id)") } }
    }

    /// The login-bearing items (`PassItem.isLoginBearing`) among the vault's items, by title (the order search shows),
    /// with the secrets `keep` names and no others.
    nonisolated static func afItems(_ rows: [VaultItem], keepTotp: Bool = false, sorted: Bool = true) -> [AFItem] {
        afItems(rows, keep: AFKeep(totp: keepTotp), sorted: sorted)
    }

    nonisolated static func afItems(_ rows: [VaultItem], keep: AFKeep, sorted: Bool = true, readOnly: Bool = false) -> [AFItem] {
        let out = rows.filter { (keep.allTypes && $0.item.type != "account") || $0.item.isLoginBearing }.map { row -> AFItem in
            let totp = row.item.totp?.isEmpty == false ? row.item.totp : nil
            var wantPassword = keep.passwordsFor.map { pg in
                row.item.urls.contains { Site.match(saved: $0, page: pg) != nil }
            } ?? false
            if let appId = keep.passwordsForApp, row.item.apps.contains(where: { $0.id == appId }) { wantPassword = true }
            if keep.passwordOf == row.id { wantPassword = true }
            var r = AFItem(id: row.id, title: row.item.title, user: row.item.username ?? "",
                          password: wantPassword ? (row.item.password ?? "") : "", urls: row.item.urls, vaultId: row.vaultId,
                          totp: keep.totp ? totp : nil, hasCode: totp != nil,
                          passkeys: row.item.passkeys.map { AFPasskey(rpId: $0.rpId, userName: $0.userName) }, type: row.item.type,
                          apps: row.item.apps.map(\.id))
            r.readOnly = readOnly
            return r
        }
        return sorted ? out.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending } : out
    }

    /// What this unlock keeps of the secrets: see `AFItem`.
    private var keep: AFKeep { AFKeep(totp: mode == .codes, allTypes: mode == .text, passwordsFor: mode == .save ? page : nil,
                                                          passwordsForApp: mode == .save && page.host.isEmpty ? app?.id : nil,
                                                          passwordOf: mode == .save ? saveRequest.flatMap { saveHint($0)?.id } : nil) }

    /// `secret`: the Face ID or linked secret, opened without Argon2id. A blob in the old (password) format does not open
    /// here (no fallback): the extension hands over to the app, which opens it with the password and reseals.
    private func open(sealed: Data, secret: Data, slot: KeyStore.SecretSlot = .bio, sealedSession: Data) async {
        guard !ended else { return }   // cancelled while Face ID was asked
        let s = session, device = store.deviceId, keep = keep, ks = store, f = fetch
        let named = named, prefetched = copyAhead, code = mode == .codes, saving = mode == .save
        let req = saving ? saveRequest : nil, pg = page, link = pg.host.isEmpty ? app : nil, sealed1 = OneItem.Answer<UnsavedLogins.Ahead>()
        let since = unlockGuard.begin()
        let waits: @MainActor @Sendable () -> Void = { [weak self] in self?.asksServer = true }
        asksServer = false
        phase = .loading
        let result: Result<Loaded, Error> = await Task.detached(priority: .userInitiated) {
            do {
                try f.unlock { try ks.unlockWithSecret(s, slot: slot, sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: device, passwordFallback: false) }
                VaultRowsCache.load(into: s)   // the vault list this iPhone kept: with no network the copies still open
                s.setPassState(state: f.planState)
                if saving {
                    if let req, let a = Self.sealAhead(s, req, page: pg, app: link) { sealed1.set(.success(a)) }
                    let asked = try Self.saveQuestion(s, fetch: f, keep: keep) {
                        let net = PassSession.signedOut(fetch: f)
                        try f.unlock { try ks.unlockWithSecret(net, slot: slot, sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: device, passwordFallback: false) }
                        VaultRowsCache.load(into: net)
                        net.setPassState(state: f.planState)
                        return net
                    }
                    if let asked { return .success(asked) }
                    await waits()   // no copies to ask from
                    f.askIfEnded(s)   // somebody may have paid since the refusal
                    let l = try Self.saveList(s, fetch: f, keep: keep)
                    return .success(Loaded(items: l.items, usages: [], session: s, cached: true, vaults: l.vaults))
                }
                var gone = false
                if let named, let copy = await prefetched?.value {
                    var kept: [UnsavedLogins.Entry] = []
                    let (read, reply) = OneItem.account(s, copy) { kept = UnsavedLogins.waiting(session: s, vaultId: named.vault, login: named.id) }
                    switch read {
                    case .item(let json):
                        if let row = Self.namedRow(json, named, code: code, kept: kept) {
                            return .success(Loaded(items: [], usages: [], session: s, cached: true, one: row, reply: reply.map { ($0, copy) }))
                        }
                    case .refused(let e): throw e
                    case .gone:
                        gone = true   // not from the copy in the list below either
                        if case .success(let json)? = reply?.value(within: 0) { ItemCache.apply(session: s, vaultId: copy.vault, from: copy.revision, reply: json) }
                    case .unknown: break
                    }
                }
                // The list: from the copies, with the server asked at the same time over a second session, so that a slow answer
                // never holds the one a pick reads from.
                let copies = VaultRowsCache.mine(ItemCache.vaults()), net = PassSession.signedOut(fetch: f)
                if copies.isEmpty { f.askIfEnded(s) }   // nothing to fill here, and somebody may have paid since
                let asked = Date(), news = OneItem.Answer<News>()
                if !copies.isEmpty {
                    if f.planState == .offline {
                        news.set(.failure(FetchError.Network(message: PassKnown.code)))   // no second unlock, no request
                    } else {
                        try f.unlock { try ks.unlockWithSecret(net, slot: slot, sealed: sealed, secret: secret, sealedSession: sealedSession, deviceId: device, passwordFallback: false) }
                        VaultRowsCache.load(into: net)   // an empty or refused list is answered with the kept rows
                        net.setPassState(state: f.planState)
                        DispatchQueue.global(qos: .userInitiated).async { news.set(Result { defer { net.lock() }; return try Self.news(net, fetch: f, keep: keep) }) }
                    }
                    if var l = Self.copied(s, copies, keep: keep) {
                        if gone, let named { l.items.removeAll { $0.id == named.id && $0.vaultId == named.vault } }
                        // A login the request names that no copy has: it can only come from the server.
                        let missing = !gone && named.map { n in !l.items.contains { $0.id == n.id && $0.vaultId == n.vault } } ?? false
                        var out = Loaded(items: l.items, usages: [], session: s, since: l.since, cached: true)
                        switch news.value(within: missing ? 15 : max(0, OneItem.wait - Date().timeIntervalSince(asked))) {
                        case .success(let n)?: out.items = Self.merged(l.items, n); out.usages = n.usages; out.fresh = n
                        case .failure(let e)? where OneItem.refuses(e): throw e
                        case .failure?: out.usesKnown = false
                        case nil: out.news = news
                        }
                        out.unsaved = UnsavedLogins.list(session: s)
                        if let n = out.fresh { out.unsaved.removeAll { !UnsavedLogins.isShown($0, vaults: n.vaults) } }
                        return .success(out)
                    }
                }
                let l = try Self.logins(s, keep: keep)
                return .success(Loaded(items: l.items, usages: try Self.loadUsages(s), session: s, since: l.since, cached: true,
                                       unsaved: UnsavedLogins.list(session: s), usesKnown: VaultRowsCache.save(from: s) && f.planState != .offline))
            } catch { s.lock(); return .failure(error) }
        }.value
        if case .success(let a)? = sealed1.value(within: 0) { ahead = a }
        if unlockGuard.begin() != since { dropAhead() }   // closed meanwhile
        switch result {
        case .success(let l):
            guard unlockGuard.keep(l.session, since: since) else { l.server?.end(); phase = .locked; return }
            if let one = l.one { fillNamed(one, l); return }
            if let news = l.news { changes = Task { await take(news, session: l.session) } }
            load(l)
            if let n = l.fresh { noteUnkept(n) }
        case .failure(let e):
            if KeyStore.isWrongFormat(e) { phase = .handOver }
            else if saving { failSave(e) }
            else { failOpen(e) }
        }
    }
}

/// Lets one of two racing ends win (`AutoFillModel.settled`).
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
        case PassFfiError.Conflict: return "conflict"
        case FetchError.Network(let m): return m
        default: return "\(e)"
        }
    }

    /// Decided on the error itself, never on the translated text.
    static func isWrongPassword(_ e: Error) -> Bool {
        let raw = raw(e)
        return raw.contains("wrong_password") || raw.contains("invalid") && raw.contains("credential") || raw == "Wrong email or password."
    }

    /// Why a kept password did not reach the vault, in the same order as `text`: the session ended, the plan, no
    /// connection, anything else.
    enum KeptCause: Equatable { case signedOut, plan, offline, other }

    static func keptCause(_ e: Error) -> KeptCause {
        let raw = raw(e)
        if raw.contains(EndedSessionFetch.code) || raw.contains("device_revoked") || raw.hasPrefix("http 401") { return .signedOut }
        if isPlanEnded(e) { return .plan }
        if ItemCache.isOffline(e) || raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") { return .offline }
        return .other
    }

    /// The plan is why it did not go: an ended plan's refusal, no Pass in the plan, or the offline cut after a refusal
    /// said so. Not a session the server ended: that one fills from the copies.
    static func isPlanEnded(_ e: Error) -> Bool {
        let raw = raw(e)
        if raw.contains(EndedSessionFetch.code) { return false }
        if raw.contains(PassKnown.code) || raw.contains("pass_not_enabled") || planRefusalIn(message: raw, known: nil) != nil { return true }
        return ItemCache.isOffline(e) && PassKnown.load()?.state == .offline
    }

    static var nothingHere: String {
        String(localized: "Your plan has ended, so Pass no longer syncs. Choose a plan, or get one copy of your vaults.")
    }

    static func text(_ e: Error) -> String {
        let raw = raw(e)
        if raw.contains(EndedSessionFetch.code) || raw.contains("device_revoked") || raw.hasPrefix("http 401") {
            return String(localized: "You were signed out. Open Pass and sign in, then try again.")
        }
        if isPlanEnded(e) { return String(localized: "Pass can't save without an active Beebeeb plan.") }
        if isWrongPassword(e) { return String(localized: "Wrong email or password.") }
        if ItemCache.isOffline(e) || raw.contains("network") || raw.contains("offline") || raw.contains("Internet") || raw.contains("connect") {
            return String(localized: "You're offline. Check your connection and try again.")
        }
        // Text of the server or the crates is for a log, not for a person.
        let technical = ["http ", "{", "bad format", "decryption", "conflict", "exception", "Failed(", "Error", "_"]
        if raw.isEmpty || technical.contains(where: raw.contains) { return String(localized: "Something went wrong. Try again in a moment.") }
        return raw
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
                Image(systemName: symbol).font(.title2).foregroundStyle(danger ? t.red : Color.primary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(danger ? t.red.opacity(0.14) : Color.clear)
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
                    if !(m.mode == .save && m.phase == .ready && (m.saveStep == .done || m.saveStep == .form || m.saveStep == .saved)) && !m.keptError {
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
        case .loading where m.asksServer: checking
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

    /// The vault is open, and the save waits for the server's list before it asks or says anything.
    private var checking: some View {
        AFMessage(symbol: "arrow.triangle.2.circlepath", title: String(localized: "Checking your vault"),
                  text: String(localized: "Pass asks the server for your latest logins first, so nothing is saved twice."),
                  titleId: "af-asks-server")
            .safeAreaInset(edge: .bottom) { ProgressView().padding(.bottom, 24).accessibilityHidden(true) }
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
                      ? String(localized: "Use \(Biometry.word), or open Pass to unlock it. Unlock to fill your login for this site.")
                      : String(localized: "Unlock to fill your login for this site."),
                  titleId: "af-locked", offlineBadge: m.isLocal)
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    // A generated password the form already has, and the vault was not opened: this is the only place it is shown.
                    if m.faceIdFailed, m.saveRequest?.interactive == false { AFUnsavedPassword(password: m.unsavedPassword) }
                    PrimaryButton(title: m.isLocal ? String(localized: "Use \(Biometry.word)") : String(localized: "Unlock with \(Biometry.word)"), systemImage: Biometry.symbol,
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
                  title: m.noSecret || m.isLocal ? String(localized: "Turn on \(Biometry.word) in Pass") : String(localized: "Open Pass to unlock"),
                  text: m.noSecret
                    ? String(localized: "Turn on \(Biometry.word) or passcode unlock in Pass to use AutoFill: open Pass, go to Settings, and switch on Unlock with \(Biometry.word). Unlock to fill your login for this site.")
                    : m.isLocal
                    ? String(localized: "Turn on \(Biometry.word) in Pass to use AutoFill. Open Pass, go to Settings, and switch on Unlock with \(Biometry.word). Unlock to fill your login for this site.")
                    : String(localized: "Open Pass and unlock it once. Then \(Biometry.word) works here. Unlock to fill your login for this site."),
                  titleId: "af-hand-over", textId: "af-hand-over-text")
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    AFUnsavedPassword(password: m.unsavedPassword).padding(.horizontal, 20)
                    AFHandOverButtons(cancel: { m.close() }, prefix: "af")
                }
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
                    if let app = m.app { Text("Picking one fills it into \(app.label). Search runs on this \(BBDevice.word).") }
                    else if m.host.isEmpty { Text("Picking one fills it into this site. Search runs on this \(BBDevice.word).") }
                    else { Text("Picking one fills it into \(m.host). Search runs on this \(BBDevice.word).") }
                }
            } else {
                #if DEBUG
                if !m.debugNote.isEmpty {   // driver T06 only: the identity store read-back (counts)
                    Section { Text(m.debugNote).font(.caption.monospaced()).accessibilityIdentifier("af-debug-note") }
                }
                #endif
                let waiting = m.unsavedHere
                if !waiting.isEmpty {
                    Section {
                        ForEach(waiting) { AFWaitingRow(login: $0) }
                    } header: { AFHeader("Not in your vault yet") } footer: {
                        VStack(alignment: .leading, spacing: 4) {
                            if waiting.count == 1 {
                                Text(m.isLocal
                                     ? String(localized: "Your password is kept on this \(BBDevice.word). When you open Pass, it tries again to save it to your vault. For now it's only on this \(BBDevice.word).")
                                     : String(localized: "Your password is kept on this \(BBDevice.word). When you open Pass with internet, it tries again to save it to your vault. For now it's only on this \(BBDevice.word)."))
                            } else {
                                Text(m.isLocal
                                     ? String(localized: "Your passwords are kept on this \(BBDevice.word). When you open Pass, it tries again to save them to your vault. For now they're only on this \(BBDevice.word).")
                                     : String(localized: "Your passwords are kept on this \(BBDevice.word). When you open Pass with internet, it tries again to save them to your vault. For now they're only on this \(BBDevice.word)."))
                            }
                            if UnsavedLogins.needsOwnVault {
                                Text(waiting.count == 1
                                     ? String(localized: "To save it, Pass may need a vault that you don't share. Make one in Pass.")
                                     : String(localized: "To save these, Pass may need a vault that you don't share. Make one in Pass."))
                            }
                        }
                    }
                }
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
                if m.canWrite && rk.best.isEmpty && !m.host.isEmpty {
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
                } else if !m.canWrite && rk.best.isEmpty && !m.host.isEmpty {
                    Section {} footer: {
                        Text("Saving a new login needs a Beebeeb plan. You can still fill the ones you have.")
                            .accessibilityIdentifier("af-plan-note")
                    }
                }
                if let app = m.app, rk.best.isEmpty && pks.isEmpty {
                    // PI-09d in an app: nothing linked to it yet; a pick from search links it.
                    Section {
                        VStack(spacing: 8) {
                            AFTile(side: 52, radius: Radius.xl) { Image(systemName: "magnifyingglass").font(.title3) }
                            Text("No login for \(app.label)").font(.title3.weight(.semibold)).multilineTextAlignment(.center)
                                .accessibilityIdentifier("af-empty")
                            Text(m.canWrite ? "Pass can't save a new login from here. Add it in the Pass app, then come back."
                                 : "Saving a new login needs a Beebeeb plan. You can still fill the ones you have.")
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
                        if let app = m.app { Text("Unlocked with \(Biometry.word). Pass only sees \(app.label).") }
                        else { Text("Unlocked with \(Biometry.word). Pass only sees this site.") }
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
    /// on any website, from the uses core keeps for the vault ("Never used" when none; left out while the uses are not known).
    private func matchLine(_ r: AFItem) -> String {
        if let app = m.app {   // an app: its name and the last use of the login anywhere
            guard m.usesKnown else { return app.label }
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
        guard m.usesKnown else { return shown }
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
            if m.canWrite, !r.readOnly, m.mode == .passwords, m.app == nil, !m.host.isEmpty, Site.needsWebsite(urls: r.urls, page: m.page) {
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
                                AFLoginRow(item: item, used: nil, chip: nil, match: nil, site: AutoFillModel.siteLine(item.urls), badge: item.hasCode ? String(localized: "Two-factor") : nil)
                            }
                            .buttonStyle(.plain).accessibilityIdentifier("af-row-\(item.title)")
                            .listRowBackground(t.card)
                        }
                    } header: { AFHeader("\(r.count) items") } footer: {
                        Text("Pick an item, then the field to insert. Search runs on this \(BBDevice.word).")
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
                Text("Tap a field to insert it where you were typing. The copy icon copies it for 60 seconds, on this \(BBDevice.word) only.")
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

    // PI-09f, PI-09o .. q (a kept password: neutral iPhone mark, Done, and Try again unless signed out)
    private func errorView(_ msg: String) -> some View {
        let kept = m.saveKept
        let retry = kept && (m.isLocal || (m.signedIn && m.keptCause != .signedOut))
        let plain = !kept && m.signedIn && !m.linkedGone
        return AFMessage(symbol: kept ? "iphone" : "info.circle",
                         title: kept ? String(localized: "Not in your vault yet")
                              : m.saveFailed ? String(localized: "Couldn't save the password")
                              : m.nothingHere ? String(localized: "Nothing on this \(BBDevice.word) yet")
                              : m.itemError ? String(localized: "Couldn't fill this item") : String(localized: "Couldn't open your vault"),
                         text: msg, textId: "af-error", danger: !kept)
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    AFUnsavedPassword(password: m.unsavedPassword)
                    if kept {
                        PrimaryButton(title: String(localized: "Done"), id: "af-error-cancel") { m.close() }
                        if retry {
                            Button(String(localized: "Try again")) { Task { await m.start() } }
                                .font(.headline).foregroundStyle(.primary).padding(.vertical, 8)
                                .accessibilityIdentifier("af-retry")
                        }
                    } else {
                        if plain {
                            PrimaryButton(title: String(localized: "Try again"), id: "af-retry") { Task { await m.start() } }
                        }
                        Button("Cancel") { m.close() }.font(.headline).foregroundStyle(.primary).padding(.vertical, 8)
                            .accessibilityIdentifier("af-error-cancel")
                    }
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

    // PI-S09. A login of another address of the site (147): a new login is the first answer, the update the second.
    private var confirm: some View {
        let new = m.newLoginFirst
        return List {
            Section {
                if let r = m.saveTarget { loginRow(r, ticked: false, site: new) }
            } header: {
                if new {
                    heading(String(localized: "Save a new login for \(m.hostLabel)?"),
                            String(localized: "The login you have is for another address."), id: "af-update-title")
                } else {
                    heading(m.host.isEmpty ? String(localized: "Update saved password for this site?")
                                           : String(localized: "Update saved password for \(m.host)?"),
                            String(localized: "This site changed the password for this login."), id: "af-update-title")
                }
            } footer: {
                if new { Text("Update puts this password in the login above and adds \(m.hostLabel) to it. The old password stays in the login's history.") }
                else { Text("The old password stays in the login's history.") }
            }
        }
        .listStyle(.insetGrouped)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 8) {
                if new {
                    PrimaryButton(title: String(localized: "Save as new login"), id: "af-save-new") { m.saveAsNew() }.disabled(m.saving)
                    second("Update this login", id: "af-update") { Task { await m.updateSaved() } }
                } else {
                    PrimaryButton(title: String(localized: "Update"), busy: m.saving, id: "af-update") { Task { await m.updateSaved() } }
                    // No user name in the request: it can be another account of this site.
                    if m.saveRequest?.user.isEmpty == true || m.temporary != nil { second("Save as new login", id: "af-save-new") { m.saveAsNew() } }
                    else { second("Not now", id: "af-not-now") { m.close() } }
                }
            }
            .padding(.horizontal, 20).padding(.bottom, 8)
        }
    }

    private func second(_ title: LocalizedStringKey, id: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action).font(.headline).foregroundStyle(.primary)
            .padding(.vertical, 8).disabled(m.saving).accessibilityIdentifier(id)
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
            VStack(spacing: 8) {
                if m.newLoginFirst {
                    PrimaryButton(title: String(localized: "Save as new login"), id: "af-save-new") { m.saveAsNew() }
                    second("Update the ticked login", id: "af-pick-continue") { m.confirmPick() }
                } else {
                    PrimaryButton(title: String(localized: "Use and update the login"), id: "af-pick-continue") { m.confirmPick() }
                        .disabled(m.saveTarget == nil)
                    second("Save as new login", id: "af-save-new") { m.saveAsNew() }
                }
            }
            .padding(.horizontal, 20).padding(.bottom, 8)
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

    private func loginRow(_ r: AFItem, ticked: Bool, site: Bool = false) -> some View {
        HStack(spacing: 12) {
            AFTile(side: 34) { Text(String(r.title.prefix(1)).uppercased()).font(.subheadline.weight(.semibold)) }
            VStack(alignment: .leading, spacing: 2) {
                Text(r.title).font(.body.weight(.medium)).lineLimit(1)
                if !r.user.isEmpty { Text(r.user).font(.footnote.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1) }
                if site, let s = AutoFillModel.siteLine(r.urls) { Text(s).font(.footnote).foregroundStyle(t.textSecondary).lineLimit(1) }
            }
            Spacer()
            if ticked { Image(systemName: "checkmark").font(.body.weight(.medium)).accessibilityHidden(true) }
        }
        .contentShape(Rectangle())
    }
}

/// A password that is in a site's form and not in the vault: dots, an eye to show it, and Copy (this iPhone only, 60 seconds).
struct AFUnsavedPassword: View {
    @Environment(\.theme) private var t
    let password: String?
    @State private var shown = false
    @State private var copied = false

    var body: some View {
        if let password {
            HStack(spacing: 10) {
                Text(shown ? password : String(repeating: "\u{2022}", count: 10)).font(.callout.monospaced()).lineLimit(shown ? 3 : 1)
                    .foregroundStyle(shown ? t.text : t.textSecondary).accessibilityIdentifier("af-unsaved-password")
                Spacer(minLength: 4)
                Button { shown.toggle() } label: { Image(systemName: shown ? "eye.slash" : "eye").frame(width: 32, height: 32) }
                    .accessibilityLabel(shown ? "Hide" : "Show")
                Button { AutoFillModel.copyText(password); copied = true } label: { Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc") }
                    .font(.subheadline.weight(.medium)).accessibilityIdentifier("af-unsaved-copy")
            }
            .buttonStyle(.borderless).tint(t.text)
            .padding(.horizontal, 14).padding(.vertical, 8)
            .background(t.card, in: RoundedRectangle(cornerRadius: Radius.xl))
            .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(t.cardBorder, lineWidth: 1))
        }
    }
}

/// A login that is only on this iPhone (`UnsavedLogins`), in the list of its site: Copy, Fill and Delete.
struct AFWaitingRow: View {
    @EnvironmentObject var m: AutoFillModel
    @Environment(\.theme) private var t
    let login: UnsavedLogins.Entry
    @State private var deleting = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(login.item.title).font(.callout.weight(.medium)).lineLimit(1)
            if let u = login.item.username { Text(u).font(.caption.monospaced()).foregroundStyle(t.textSecondary).lineLimit(1) }
            AFUnsavedPassword(password: login.item.password)
            HStack {
                Button("Fill") { m.fill(login) }.tint(t.text).accessibilityIdentifier("af-unsaved-fill")
                Spacer()
                Button("Delete", role: .destructive) { deleting = true }.foregroundStyle(t.redText).accessibilityIdentifier("af-unsaved-delete")
            }
            .font(.subheadline.weight(.medium)).buttonStyle(.borderless)
        }
        .listRowBackground(t.card)
        .confirmationDialog("Delete this password? It is not in your vault.", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { m.forget(login) }
        }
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
                                  "Open Pass to sign in, or to make a vault on this \(BBDevice.word). Your logins show up here after that.",
                                  id: "af-config-setup")
                        Divider().padding(.leading, 56)
                    }
                    configRow(Biometry.symbol, faceId ? "Unlock with \(Biometry.word)" : "Unlock with your password",
                              faceId ? "Pass asks for \(Biometry.word) before it shows your logins. Your vault stays encrypted until then."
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
