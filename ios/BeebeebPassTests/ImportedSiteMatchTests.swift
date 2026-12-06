import XCTest
@testable import Beebeeb_Pass

/// pass-ios-launch 57: logins as an import stores them (with a path, without a scheme, a parent domain) must be offered
/// on admin.beebeeb.io. Made-up data only.
final class ImportedSiteMatchTests: XCTestCase {
    func testImportedUrlShapesMatchTheSubdomainPage() throws {
        let page = try XCTUnwrap(Site.page(of: "admin.beebeeb.io"))
        for saved in ["https://admin.beebeeb.io/login", "admin.beebeeb.io", "https://beebeeb.io", "app.beebeeb.io",
                      "http://x.beebeeb.io/a/b?q=1", "https://www.beebeeb.io/"] {
            XCTAssertNotNil(Site.match(saved: saved, page: page), saved)
        }
        XCTAssertNil(Site.match(saved: "https://beebeeb.example.org", page: page))
    }
}
