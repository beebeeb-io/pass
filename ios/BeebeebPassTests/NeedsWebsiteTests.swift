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
    func testSavedWebsiteForNewHost() {
        XCTAssertEqual(page("https://crm.example.com/x").savedWebsite, "crm.example.com/x")
        XCTAssertEqual(page("http://example.com").savedWebsite, "http://example.com")
    }
}
