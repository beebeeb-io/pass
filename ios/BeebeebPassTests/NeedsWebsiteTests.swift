import XCTest
@testable import Beebeeb_Pass

/// The "add this website to the login?" rule (pass-ios-autofill-save 01). Made-up data only.
final class NeedsWebsiteTests: XCTestCase {
    private func page(_ s: String) -> SitePage { Site.page(of: s, kind: .url)! }

    func testSameHostNeedsNothing() {
        XCTAssertFalse(Site.needsWebsite(urls: ["example.com"], page: page("https://example.com/login")))
        XCTAssertFalse(Site.needsWebsite(urls: ["https://www.example.com/a"], page: page("https://example.com")))
    }
    func testOtherHostNeedsIt() {
        XCTAssertTrue(Site.needsWebsite(urls: ["example.com"], page: page("https://example.org")))
        XCTAssertTrue(Site.needsWebsite(urls: [], page: page("https://example.com")))
    }
    func testSubdomainNeedsIt() {
        XCTAssertTrue(Site.needsWebsite(urls: ["example.com"], page: page("https://crm.example.com")))
        XCTAssertTrue(Site.needsWebsite(urls: ["crm.example.com"], page: page("https://example.com")))
    }
    func testHttpVersusHttps() {
        XCTAssertTrue(Site.needsWebsite(urls: ["https://example.com"], page: page("http://example.com")))
        XCTAssertFalse(Site.needsWebsite(urls: ["http://example.com", "other.com"], page: page("http://example.com")))
    }
    func testUntrustedPageNeverPrompts() {
        XCTAssertNil(Site.page(of: "com.example.app", kind: .untrusted))
        XCTAssertFalse(Site.needsWebsite(urls: ["example.com"], page: SitePage(host: "", path: "")))
    }
    /// 114: "Add radarr... to this login" saves the full host (with its port), no path, and the page is covered afterwards.
    func testAddingHostKeepsPortAndDropsPath() {
        let sonarr = ["sonarr.home.example"]
        let radarr = page("https://radarr.home.example/login")
        XCTAssertEqual(radarr.addingHost(to: sonarr), ["sonarr.home.example", "radarr.home.example"])
        let ported = page("https://radarr.home.example:7878/login")
        XCTAssertEqual(ported.savedHost, "https://radarr.home.example:7878")
        let added = ported.addingHost(to: sonarr)
        XCTAssertEqual(added.last, "https://radarr.home.example:7878")
        XCTAssertFalse(Site.needsWebsite(urls: added, page: ported))
        XCTAssertEqual(ported.addingHost(to: added), added)   // once
    }
    func testSavedWebsiteForNewHost() {
        XCTAssertEqual(page("https://crm.example.com/x").savedWebsite, "crm.example.com/x")
        XCTAssertEqual(page("http://example.com").savedWebsite, "http://example.com")
    }
}
