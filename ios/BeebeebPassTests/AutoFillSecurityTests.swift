import AuthenticationServices
import XCTest
@testable import Beebeeb_Pass

/// Security sweep fixes (pass-security-sweep/ios-autofill.md): F1 identifier kinds, F2 scheme and port in the exact
/// tier and the no-tap fill, F4 passkey registration target. Made-up data only.
final class AutoFillSecurityTests: XCTestCase {
    private func page(_ s: String) throws -> SitePage { try XCTUnwrap(Site.page(of: s)) }
    private func tier(_ saved: String, _ pg: String) throws -> MatchTier? { Site.tier(saved: saved, page: try page(pg))?.tier }

    // MARK: F2, origin parsing

    func testPageCarriesSchemeAndEffectivePort() throws {
        let a = try page("https://Bank.Example/login")
        XCTAssertEqual([a.scheme, a.host, a.path], ["https", "bank.example", "/login"]); XCTAssertEqual(a.port, 443)
        let b = try page("http://192.0.2.91/login.cgi")
        XCTAssertEqual([b.scheme, b.host, b.path], ["http", "192.0.2.91", "/login.cgi"]); XCTAssertEqual(b.port, 80)
        XCTAssertEqual(try page("https://host.example:8443").port, 8443)
        XCTAssertEqual(try page("host.example").scheme, "https")   // no scheme: https
        XCTAssertEqual(try page("host.example").port, 443)
        XCTAssertEqual(try page("http://host.example:80/x").port, 80)
    }

    // MARK: F2, the exact tier needs the same origin

    func testHttpsLoginIsNotExactOnHttpOrAnotherPort() throws {
        XCTAssertEqual(try tier("https://bank.example", "https://bank.example/login"), .host)
        XCTAssertEqual(try tier("https://bank.example/login", "https://bank.example/login"), .page)
        XCTAssertEqual(try tier("bank.example", "https://bank.example"), .host)   // saved without scheme = https
        // http page, https login: listed lower, never exact.
        XCTAssertEqual(try tier("https://bank.example", "http://bank.example"), .hostOtherOrigin)
        XCTAssertEqual(try tier("bank.example/login", "http://bank.example/login"), .hostOtherOrigin)
        // another port on the same host.
        XCTAssertEqual(try tier("https://bank.example", "https://bank.example:8443"), .hostOtherOrigin)
        XCTAssertEqual(try tier("https://bank.example:8443/a", "https://bank.example/a"), .hostOtherOrigin)
        // default port written out is the same origin.
        XCTAssertEqual(try tier("https://bank.example:443/a", "https://bank.example/a"), .page)
        // http saved, https asked: also not exact.
        XCTAssertEqual(try tier("http://bank.example", "https://bank.example"), .hostOtherOrigin)
    }

    /// The owner's plain-http LAN logins by IP address stay exact (Best match, no-tap fill) on their own pages.
    func testHttpLanIpLoginsStayExact() throws {
        XCTAssertEqual(try tier("http://192.0.2.91/login.cgi", "http://192.0.2.91/login.cgi"), .page)
        XCTAssertEqual(try tier("http://192.0.2.91/login.cgi", "http://192.0.2.91"), .host)
        XCTAssertEqual(try tier("http://192.0.2.94", "http://192.0.2.94/"), .host)
        XCTAssertEqual(try tier("http://192.0.2.94", "http://192.0.2.94/index.html"), .host)
        XCTAssertEqual(try tier("http://192.0.2.94", "http://192.0.2.94:80/"), .host)
        XCTAssertEqual(try tier("http://192.0.2.94", "http://192.0.2.94:8080/"), .hostOtherOrigin)
        XCTAssertEqual(try tier("http://192.0.2.94", "https://192.0.2.94/"), .hostOtherOrigin)
        let s = LoginRank.sections([RankInput(id: "router", vaultId: "v", title: "Router", urls: ["http://192.0.2.91/login.cgi"])],
                                   page: try page("http://192.0.2.91/login.cgi"), usage: [])
        XCTAssertEqual(s.best.map(\.id), ["router"])
    }

    func testOtherOriginIsListedButNeverBestMatch() throws {
        let logins = [RankInput(id: "bank", vaultId: "v", title: "Bank", urls: ["https://bank.example"])]
        let s = LoginRank.sections(logins, page: try page("http://bank.example/login"), usage: [])
        XCTAssertTrue(s.best.isEmpty)
        XCTAssertEqual(s.other.map(\.id), ["bank"])
        XCTAssertEqual(s.other.first?.chipHost, "https://bank.example")
    }

    func testOtherOriginRanksBelowExactAndAboveSubdomain() throws {
        let logins = [RankInput(id: "sub", vaultId: "v", title: "A", urls: ["https://a.bank.example"]),
                      RankInput(id: "https", vaultId: "v", title: "B", urls: ["https://bank.example"]),
                      RankInput(id: "http", vaultId: "v", title: "C", urls: ["http://bank.example"])]
        let order = LoginRank.ordered(logins, page: try page("http://bank.example"), usage: []).map(\.id)
        XCTAssertEqual(order, ["http", "https", "sub"])
    }

    func testNewLoginWebsiteKeepsANonDefaultOrigin() throws {
        XCTAssertEqual(try page("https://bank.example/login").savedWebsite, "bank.example/login")
        XCTAssertEqual(try page("http://192.0.2.91/login.cgi").savedWebsite, "http://192.0.2.91/login.cgi")
        XCTAssertEqual(try page("https://host.example:8443/a").savedWebsite, "https://host.example:8443/a")
        // What is saved for an http page is exact for that page again.
        let pg = try page("http://192.0.2.94")
        XCTAssertEqual(Site.tier(saved: pg.savedWebsite, page: pg)?.tier, .host)
    }

    func testSiteMatchDemotesOtherOriginToSite() throws {
        XCTAssertEqual(Site.match(saved: "https://bank.example/login", page: try page("https://bank.example/login")), .page(specificity: 1))
        XCTAssertEqual(Site.match(saved: "https://bank.example/login", page: try page("http://bank.example/login")), .site)
    }

    func testOtherOriginShowsChipAndIsNotBestMatch() throws {
        let pg = try page("https://bank.example/login")
        func sections(_ saved: String) -> RankedSections {
            LoginRank.sections([RankInput(id: "a", vaultId: "v", title: "A", urls: [saved])], page: pg, usage: [])
        }
        let http = sections("http://bank.example/login"), port = sections("https://bank.example:8443/login")
        XCTAssertTrue(http.best.isEmpty); XCTAssertEqual(http.other.first?.chipHost, "http://bank.example")
        XCTAssertTrue(port.best.isEmpty); XCTAssertEqual(port.other.first?.chipHost, "https://bank.example:8443")
        XCTAssertEqual(sections("https://bank.example/login").best.first?.id, "a")
    }

    // MARK: F1, identifier kinds

    func testIdentifierKinds() throws {
        let url = ASCredentialServiceIdentifier(identifier: "http://192.0.2.91/login.cgi", type: .URL)
        let domain = ASCredentialServiceIdentifier(identifier: "bank.example", type: .domain)
        XCTAssertEqual(CredentialProviderViewController.kind(url), .url)
        XCTAssertEqual(CredentialProviderViewController.kind(domain), .domain)
        let u = try XCTUnwrap(CredentialProviderViewController.page([url]))
        XCTAssertEqual([u.scheme, u.host, u.path], ["http", "192.0.2.91", "/login.cgi"])
        let d = try XCTUnwrap(CredentialProviderViewController.page([domain]))
        XCTAssertEqual([d.scheme, d.host, d.path], ["https", "bank.example", ""]); XCTAssertEqual(d.port, 443)
        if #available(iOS 26.2, *) {
            let app = ASCredentialServiceIdentifier(identifier: "bank.example", type: .app, displayName: "Bank")
            XCTAssertEqual(CredentialProviderViewController.kind(app), .untrusted)
            XCTAssertNil(CredentialProviderViewController.page([app]))
            // An App ID listed first never names the page; a trusted identifier after it does.
            XCTAssertEqual(CredentialProviderViewController.page([app, domain])?.host, "bank.example")
        }
    }

    func testUntrustedKindIsNoPage() {
        XCTAssertNil(Site.page(of: "paypal.com", kind: .untrusted))
        XCTAssertNil(Site.page(of: "TEAMID.paypal.com", kind: .untrusted))
        XCTAssertEqual(Site.page(of: "https://paypal.com/x", kind: .domain)?.path, "")
        XCTAssertEqual(Site.page(of: "paypal.com", kind: .domain)?.scheme, "https")
    }

    // MARK: the no-tap fill gate

    private func gate(_ urls: [String], page pg: String, mode: AutoFillModel.Mode = .passwords, hide: Bool = false,
                      passkeys: Bool = false) throws -> String? {
        let items = urls.enumerated().map { AFItem(id: "i\($0.offset)", title: "T\($0.offset)", user: "u", password: "", urls: [$0.element]) }
        let p = Site.page(of: pg) ?? SitePage(host: "", path: "")
        let rk = LoginRank.sections(items.map { RankInput(id: $0.id, vaultId: "v", title: $0.title, urls: $0.urls) }, page: p, usage: [])
        return AutoFillModel.soleBestMatch(mode: mode, hidePasskeyRow: hide, host: p.host, passkeysHere: passkeys,
                                           ranked: rk, byId: Dictionary(uniqueKeysWithValues: items.map { ($0.id, $0) }))?.id
    }

    func testSoleBestMatchGate() throws {
        XCTAssertEqual(try gate(["https://bank.example"], page: "https://bank.example/login"), "i0")
        XCTAssertEqual(try gate(["http://192.0.2.91/login.cgi"], page: "http://192.0.2.91/login.cgi"), "i0")
        XCTAssertEqual(try gate(["http://192.0.2.94"], page: "http://192.0.2.94"), "i0")
        XCTAssertNil(try gate(["https://bank.example"], page: "http://bank.example/login"))       // scheme
        XCTAssertNil(try gate(["https://bank.example"], page: "https://bank.example:8443/login")) // port
        XCTAssertNil(try gate(["https://bank.example", "bank.example/x"], page: "https://bank.example"))  // two
        XCTAssertNil(try gate(["https://a.bank.example"], page: "https://bank.example"))         // not exact
        XCTAssertNil(try gate(["https://bank.example"], page: "https://bank.example", mode: .codes))
        XCTAssertNil(try gate(["https://bank.example"], page: "https://bank.example", hide: true))
        XCTAssertNil(try gate(["https://bank.example"], page: "https://bank.example", passkeys: true))
        // An untrusted identifier gives no page (empty host): nothing is filled.
        XCTAssertNil(try gate(["https://bank.example"], page: ""))
    }

    // MARK: F4, where a new passkey goes

    private func row(_ vault: String, _ id: String, role: String, urls: [String], user: String = "",
                     passkeys: [[String: Any]] = []) -> PasskeyModel.Row {
        PasskeyModel.Row(vault: vault, id: id, revision: 1,
                         item: ["type": "login", "title": "T-\(id)", "urls": urls, "passkeys": passkeys,
                                "fields": [["id": "f", "name": "username", "kind": "text", "value": user]]],
                         vaultRole: role, vaultName: "Vault \(vault)")
    }

    func testRegisterTargetIsNeverAVaultSomeoneElseOwns() {
        let shared = row("theirs", "a", role: "editor", urls: ["example.com"])
        XCTAssertNil(PasskeyModel.registerTarget([shared], rp: "example.com", user: "anna"))
        XCTAssertEqual(PasskeyModel.sharedRegisterTarget([shared], rp: "example.com", user: "anna")?.id, "a")
        let mgr = row("theirs", "b", role: "manager", urls: ["example.com"], user: "anna")
        XCTAssertNil(PasskeyModel.registerTarget([mgr], rp: "example.com", user: "anna"))
        // An existing passkey for the rp and user in a shared vault (rule 1) is not the default either.
        let pk = row("theirs", "c", role: "editor", urls: [], passkeys: [["rp_id": "example.com", "user_name": "anna"]])
        XCTAssertNil(PasskeyModel.registerTarget([pk], rp: "example.com", user: "anna"))
        // A viewer vault is not even offered.
        XCTAssertNil(PasskeyModel.sharedRegisterTarget([row("v", "d", role: "viewer", urls: ["example.com"])], rp: "example.com", user: "anna"))
    }

    func testRegisterTargetPrefersTheOwnedLogin() {
        let shared = row("theirs", "a", role: "editor", urls: ["example.com"], user: "anna")
        let mine = row("mine", "b", role: "owner", urls: ["example.com"])
        XCTAssertEqual(PasskeyModel.registerTarget([shared, mine], rp: "example.com", user: "anna")?.id, "b")
    }
}
