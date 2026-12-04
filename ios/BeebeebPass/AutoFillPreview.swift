#if DEBUG
import AuthenticationServices
import SwiftUI

/// DEBUG-only (`BB_AUTOFILL_PREVIEW=<frame id>`): the extension's own AutoFillSheet / PasskeySheet in the state of one
/// board frame (PK-TOP, PK-NONE, PK-AVAIL, PI-09, 09b, 09e, 09f, 09i, 09l, S06, S06b, S07, S07b, S08, S08b, S09, S09b, O06, O10, O10b), fixture items, no account,
/// no network, as a sheet over a plain page. Sets only `phase`, `all`, `usages` (in memory, nothing written), `path`,
/// `isLocal`, `query`, `searching`, `mode`, `saveRequest`, `saveStep`, `saveCandidates`, `saveTarget`, `candidates`,
/// `target` on the models. `PI-S09-save` is the one id that writes: it runs PI-S09's Update against the offline debug
/// vault on this simulator (the login the driver made), then shows how many revisions that login's history holds.
struct AutoFillPreview: View {
    let frame: String
    @State private var shown = true
    @StateObject private var autofill: AutoFillModel
    @StateObject private var passkey: PasskeyModel
    /// `PI-S09-save`: "history revisions=<n>" once Done ended the request (a count only, never a password).
    @State private var history = ""

    private static let host = "crm.northwind.studio"

    init(frame: String) {
        self.frame = frame
        let page = Self.page(frame)
        let a = AutoFillModel(host: page.host, pick: { _, _ in }, cancel: {})
        a.path = page.path
        let p = PasskeyModel(op: Self.op(frame), completeRegistration: { _ in }, completeAssertion: { _ in }, done: { _ in })
        Self.configure(frame, a, p)
        _autofill = StateObject(wrappedValue: a)
        _passkey = StateObject(wrappedValue: p)
    }

    /// The page the frame's sheet asks about (its host line).
    private static func page(_ f: String) -> SitePage {
        switch f {
        case "PI-S07", "PI-S07b": return Site.page(of: "github.com") ?? SitePage(host: host, path: "")
        case "PI-S08", "PI-S09", "PI-S09b", "PI-S09-save": return Site.page(of: "github.com") ?? SitePage(host: host, path: "")
        case "PI-S08b": return Site.page(of: "login.github.com/orgs/northwind") ?? SitePage(host: host, path: "")
        default: return SitePage(host: host, path: "")
        }
    }

    private static func usesConfig(_ f: String) -> Bool { ["PI-S06", "PI-S06b"].contains(f) }

    private static func usesPasskey(_ f: String) -> Bool { ["PI-09i", "PI-O10", "PI-O10b", "PK-TOP"].contains(f) }

    private static func op(_ f: String) -> PasskeyOp {
        if f == "PI-09i" || f == "PK-TOP" {
            return .assert(rp: host, clientDataHash: Data(), allowed: [], credentialID: nil)
        }
        let id = ASPasskeyCredentialIdentity(relyingPartyIdentifier: host, userName: "anna@northwind.studio",
                                             credentialID: Data([1]), userHandle: Data([2]))
        return .register(ASPasskeyCredentialRequest(credentialIdentity: id, clientDataHash: Data(),
                                                    userVerificationPreference: .preferred, supportedAlgorithms: [],
                                                    extensionInput: nil as ASPasskeyRegistrationCredentialExtensionInput?))
    }

    private static let items = [
        AFItem(id: "1", title: "Northwind CRM", user: "anna@northwind.studio", password: "", urls: [host]),
        AFItem(id: "2", title: "Northwind CRM (admin)", user: "crm-admin", password: "", urls: [host]),
        AFItem(id: "3", title: "Payroll", user: "anna.visser", password: "", urls: ["payroll.example"]),
        AFItem(id: "4", title: "Payment gateway", user: "merchant-admin", password: "", urls: ["pay.example"]),
    ]

    /// PI-S08: one login saved for the page. PI-S08b: one per section; the recent one was used 2 days ago.
    private static let oneLogin = [AFItem(id: "g1", title: "GitHub", user: "anna-visser", password: "", urls: ["github.com"], vaultId: "v")]
    private static let threeLogins = [
        AFItem(id: "g1", title: "GitHub (Northwind SSO)", user: "anna-visser", password: "",
               urls: ["login.github.com/orgs/northwind"], vaultId: "v"),
        AFItem(id: "g2", title: "GitHub", user: "anna@northwind.studio", password: "", urls: ["login.github.com/login"], vaultId: "v"),
        AFItem(id: "g3", title: "GitHub (deploy bot)", user: "northwind-bot", password: "", urls: ["github.com"], vaultId: "v"),
    ]

    /// PI-S07: two GitHub logins with a one-time code, one login without, one code for another site. The secrets are made
    /// up; the codes on screen are totpState's output for them at the current time.
    private static let codeLogins = [
        AFItem(id: "c1", title: "GitHub", user: "anna-visser", password: "", urls: ["github.com"], vaultId: "v",
               totp: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
        AFItem(id: "c2", title: "GitHub", user: "northwind-bot", password: "", urls: ["github.com"], vaultId: "v",
               totp: "MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U"),
        AFItem(id: "c3", title: "GitHub (read-only)", user: "anna-ro", password: "", urls: ["github.com"], vaultId: "v"),
        AFItem(id: "c4", title: "Payroll", user: "anna.visser", password: "", urls: ["payroll.example"], vaultId: "v",
               totp: "ONSWG4TFOQYTEMZUGU3DOOBZGAYDAMBQ"),
    ]

    /// PI-S09 / S09b: the saved login the site changed the password of. Made-up passwords, never on screen.
    private static let changed = AFItem(id: "g1", title: "GitHub", user: "anna-visser", password: "", urls: ["github.com"], vaultId: "v")
    private static let newPassword = "preview-New-pass-58!"
    private static let debugVaultPassword = "debug-pw-1234"   // LocalStore.seedDebugVault's throwaway vault

    private static func configure(_ f: String, _ a: AutoFillModel, _ p: PasskeyModel) {
        switch f {
        case "PI-S09", "PI-S09b":
            a.mode = .save; a.saveRequest = AFSaveRequest(user: changed.user, password: newPassword, title: nil)
            a.saveTarget = changed; a.saveStep = f == "PI-S09" ? .confirm : .done; a.phase = .ready
        case "PI-09l":
            a.mode = .save; a.saveRequest = AFSaveRequest(user: "", password: newPassword, title: nil)
            a.saveCandidates = [items[0]]; a.saveTarget = items[0]; a.saveStep = .pick; a.phase = .ready
        case "PI-S09-save":
            a.mode = .save; a.saveRequest = AFSaveRequest(user: changed.user, password: newPassword, title: nil)
            a.phase = .loading
        case "PI-09": a.phase = .locked
        case "PI-O06": a.isLocal = true; a.phase = .locked
        case "PI-S07": a.mode = .codes; a.all = codeLogins; a.phase = .ready
        case "PI-S07b": a.mode = .codes; a.phase = .locked
        case "PI-S08": a.all = oneLogin; a.phase = .ready
        case "PI-S08b":
            var u = LoginUsage(vaultId: "v")
            u.record(itemId: "g2", page: SitePage(host: "login.github.com", path: ""), at: .now.addingTimeInterval(-2 * 86_400))
            a.all = threeLogins; a.usages = [u]; a.phase = .ready
        case "PI-09b": a.all = items; a.phase = .ready
        case "PI-09e": a.all = items; a.query = "pay"; a.searching = true; a.phase = .ready
        case "PI-09f":
            a.phase = .error("Pass couldn't read the vault on this iPhone, so nothing was filled. Open Pass to check it, then try again.")
        case "PI-09i":
            p.candidates = [PasskeyCandidate(id: "c1", title: "Northwind CRM", user: "anna@northwind.studio", record: "{}")]
            p.phase = .pick
        case "PK-TOP":
            // A passkey request: the passkey for the site first, then its password logins (public fields only).
            p.candidates = [PasskeyCandidate(id: "c1", title: "Northwind CRM", user: "anna@northwind.studio", record: "{}",
                                             rp: host, used: String(localized: "Used 2 days ago"))]
            p.passwords = Array(items.prefix(2))
            p.passwordFallback = { _, _ in }
            p.phase = .pick
        case "PK-NONE": a.all = items; a.hidePasskeyRow = true; a.phase = .ready   // no passkey for the site: passwords only
        case "PK-AVAIL":
            // A password-only request for a site whose vault holds a passkey: one "Passkey available" row first.
            var withKey = items
            withKey[0].passkeys = [AFPasskey(rpId: host, userName: "anna@northwind.studio")]
            a.all = withKey; a.phase = .ready
        case "PI-O10": p.phase = .locked
        case "PI-O10b": p.target = "Northwind CRM"; p.phase = .confirmRegister
        default: break
        }
    }

    /// Which section each fixture login lands in for 4 pages, through LoginRank.sections (task 53 results.md). `PI-RANK`.
    private static func rankTable() -> String {
        let logins = [("A", "github.com"), ("B", "login.github.com/orgs/northwind"), ("C", "login.github.com/login"),
                      ("D", "gist.github.com"), ("E", "example.co.uk"), ("F", "evil-github.com")]
        let input = logins.map { RankInput(id: $0.0, vaultId: "v", title: $0.0, urls: [$0.1]) }
        var u = LoginUsage(vaultId: "v")
        u.record(itemId: "D", page: SitePage(host: "login.github.com", path: ""), at: .now.addingTimeInterval(-86_400))
        var out: [String] = []
        for pg in ["github.com", "login.github.com/orgs/northwind", "login.github.com/orgs/northwind/people", "shop.example.co.uk"] {
            guard let page = Site.page(of: pg) else { continue }
            let r = LoginRank.sections(input, page: page, usage: [u])
            func ids(_ rows: [RankedRow]) -> String { rows.map(\.id).joined(separator: ",").isEmpty ? "-" : rows.map(\.id).joined(separator: ",") }
            out.append("| \(pg) | best \(ids(r.best)) | recent \(ids(r.recent)) | other(\(r.site)) \(ids(r.other)) |")
        }
        return (["saved: " + logins.map { "\($0.0)=\($0.1)" }.joined(separator: " ") + "; D used on login.github.com yesterday"] + out)
            .joined(separator: "\n")
    }

    /// How many past revisions the offline debug vault's history holds for the changed login (-1: not readable).
    /// The offline store lists the revisions a save replaced, not the live one. A count only, never a password.
    private static func historyCount() async -> Int {
        await Task.detached {
            guard let s = try? PassSession.localOpenPassword(storage: GroupStorage.shared,
                                                             fetch: URLSessionFetch(base: "http://localhost:1"),
                                                             password: debugVaultPassword) else { return -1 }
            defer { s.lock() }
            var n = -1
            for v in (try? Decode.vaults(try s.listVaults())) ?? [] {
                let rows = (try? Decode.items(try s.pullItems(vaultId: v.id, since: 0), vault: v.id)) ?? []
                for row in rows where row.item.type == "login" && row.item.title == changed.title {
                    n = ((try? s.itemHistory(vaultId: v.id, itemId: row.id)).flatMap { try? Decode.revisions($0) })?.count ?? -1
                }
            }
            return n
        }.value
    }

    /// `PI-S09-save`: the history is counted before the request runs and again once Done closed the sheet.
    private func runSaveLeg() async {
        let before = await Self.historyCount()
        autofill.completeSave = {
            shown = false
            Task { history = "history revisions=\(await Self.historyCount()) before=\(before)" }
        }
        await autofill.debugOpenLocal(password: Self.debugVaultPassword)
    }

    var body: some View {
        if frame == "PI-RANK" {
            Text(Self.rankTable()).font(.caption.monospaced()).accessibilityIdentifier("af-rank-table")
        } else {
        Themed {
            VStack(alignment: .leading, spacing: 12) {
                Text(Self.host).font(.footnote.monospaced())
                Text("Northwind CRM").font(.largeTitle.bold())
                Text("Sign in to continue.").sectionText()
                if !history.isEmpty { Text(history).font(.footnote.monospaced()) }
                Spacer()
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .accessibilityIdentifier("af-preview-\(frame)")
            .task { if frame == "PI-S09-save" { await runSaveLeg() } }
            .sheet(isPresented: $shown) {
                Themed {
                    if Self.usesConfig(frame) { AutoFillConfigView(hasVault: frame == "PI-S06", faceId: true) {} }
                    else if Self.usesPasskey(frame) { PasskeySheet().environmentObject(passkey) }
                    else { AutoFillSheet().environmentObject(autofill) }
                }
                .presentationDetents(["PI-09e", "PI-S08b", "PI-S06", "PI-S06b"].contains(frame) ? [.large] : [.medium, .large])
            }
        }
        }
    }
}
#endif
