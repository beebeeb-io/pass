import XCTest
@testable import Beebeeb_Pass

/// "Add this site to the login" in the AutoFill list (Guus 12-18): a login saved for one host, opened on a sibling host.
/// Made-up data only.
final class AutoFillAddSiteTests: XCTestCase {
    private func page(_ s: String) -> SitePage { Site.page(of: s, kind: .url)! }

    func testSiblingHostIsAddedWithItsPort() {
        let item: [String: Any] = ["type": "login", "title": "Arr", "urls": ["sonarr.k34.example.test"]]
        let out = AutoFillModel.addingWebsite(to: item, page: page("http://radarr.k34.example.test:7878/login"))
        XCTAssertEqual(out["urls"] as? [String], ["sonarr.k34.example.test", "http://radarr.k34.example.test:7878/login"])
        XCTAssertEqual(out["title"] as? String, "Arr")
    }

    func testHttpsHostIsAddedBare() {
        let item: [String: Any] = ["urls": ["sonarr.k34.example.test"]]
        let out = AutoFillModel.addingWebsite(to: item, page: page("https://radarr.k34.example.test"))
        XCTAssertEqual(out["urls"] as? [String], ["sonarr.k34.example.test", "radarr.k34.example.test"])
    }

    func testSecondAddIsANoOp() {
        let p = page("http://radarr.k34.example.test:7878")
        let once = AutoFillModel.addingWebsite(to: ["urls": ["sonarr.k34.example.test"]], page: p)
        let twice = AutoFillModel.addingWebsite(to: once, page: p)
        XCTAssertEqual(twice["urls"] as? [String], once["urls"] as? [String])
    }

    func testItemWithoutUrlsGetsTheWebsite() {
        let out = AutoFillModel.addingWebsite(to: ["type": "login"], page: page("https://radarr.k34.example.test"))
        XCTAssertEqual(out["urls"] as? [String], ["radarr.k34.example.test"])
    }
}
