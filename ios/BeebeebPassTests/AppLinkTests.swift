import AuthenticationServices
import XCTest
@testable import Beebeeb_Pass

/// pass-ios-app-autofill 02: linking an App ID to a login writes only the item key `apps` (and `updated`); every other
/// raw key stays as it was and `urls` never gains the App ID. Made-up data only.
final class AppLinkTests: XCTestCase {
    private let app = AppPage(id: "R8352WDJJR.io.beebeeb.pass.testlogin", name: "Test Login")

    private func raw() -> [String: Any] {
        [
            "v": 2, "type": "login", "title": "GitHub", "created": 1, "updated": 2,
            "urls": ["https://github.com", "gist.github.com"],
            "fields": [["id": "u", "name": "username", "kind": "text", "value": "anna"],
                       ["id": "p", "name": "password", "kind": "hidden", "value": "pw-1"]],
            "passkeys": [["id": "k", "rp_id": "github.com", "user_name": "anna", "user_handle": "aGk", "credential_id": "Y2k",
                          "created": 3, "key": "secret-key"]],
            "x_future_key": ["nested": [1, 2, 3]], "notes": "n", "tags": ["work"], "favorite": true,
        ]
    }

    private func json(_ o: Any) -> String {
        String(data: try! JSONSerialization.data(withJSONObject: o, options: [.sortedKeys]), encoding: .utf8)!
    }

    /// Every key but `apps` and `updated`, as sorted JSON.
    private func rest(_ o: [String: Any]) -> String { json(o.filter { $0.key != "apps" && $0.key != "updated" }) }

    func testLinkAddsOnceAndKeepsEveryOtherKey() throws {
        let before = raw()
        let once = AppLinks.linked(before, app: app, now: 1_000)
        let apps = try XCTUnwrap(once["apps"] as? [[String: Any]])
        XCTAssertEqual(apps.count, 1)
        XCTAssertEqual(apps[0]["id"] as? String, app.id)
        XCTAssertEqual(apps[0]["name"] as? String, "Test Login")
        XCTAssertEqual((apps[0]["added"] as? NSNumber)?.int64Value, 1_000)
        XCTAssertEqual((once["updated"] as? NSNumber)?.int64Value, 1_000)
        XCTAssertEqual(rest(once), rest(before))
        XCTAssertEqual(once["urls"] as? [String], ["https://github.com", "gist.github.com"])

        // A second link is a no-op: nothing changes, not even `updated`.
        let twice = AppLinks.linked(once, app: AppPage(id: app.id, name: "Renamed"), now: 2_000)
        XCTAssertEqual(json(twice), json(once))

        // The decoded item sees it; urls never gain the App ID.
        let item = try JSONDecoder().decode(PassItem.self, from: Data(json(once).utf8))
        XCTAssertEqual(item.apps, [LinkedApp(id: app.id, name: "Test Login", added: 1_000)])
        XCTAssertFalse(item.urls.contains { $0.contains(app.id) || $0.contains("testlogin") })
        XCTAssertTrue(AppLinks.isLinked(item.apps, appId: app.id))
        XCTAssertFalse(AppLinks.isLinked(item.apps, appId: "io.other.app"))
    }

    func testLinkKeepsOtherAppsAndUnknownEntries() throws {
        var before = raw()
        before["apps"] = [["id": "io.other.app", "name": "Other", "added": 5, "x": true], "not-an-object"] as [Any]
        let after = AppLinks.linked(before, app: app, now: 9)
        let apps = try XCTUnwrap(after["apps"] as? [Any])
        XCTAssertEqual(apps.count, 3)
        XCTAssertEqual(json(Array(apps.prefix(2))), json(before["apps"]!))
        XCTAssertEqual(rest(after), rest(before))
        // A malformed entry never makes the item unreadable: the good entries still decode.
        let item = try JSONDecoder().decode(PassItem.self, from: Data(json(after).utf8))
        XCTAssertEqual(item.apps.map(\.id), ["io.other.app", app.id])
    }

    func testUnlinkRemovesOnlyThatApp() throws {
        var before = raw()
        before["apps"] = [["id": "io.other.app", "name": "Other", "added": 5], ["id": app.id, "name": "Test Login", "added": 6]]
        let after = AppLinks.unlinked(before, appId: app.id, now: 7)
        XCTAssertEqual((after["apps"] as? [[String: Any]])?.compactMap { $0["id"] as? String }, ["io.other.app"])
        XCTAssertEqual((after["updated"] as? NSNumber)?.int64Value, 7)
        XCTAssertEqual(rest(after), rest(before))
        // Not linked: unchanged.
        XCTAssertEqual(json(AppLinks.unlinked(raw(), appId: app.id, now: 8)), json(raw()))
        XCTAssertEqual(json(AppLinks.unlinked(after, appId: app.id, now: 8)), json(after))
    }

    func testMissingOrMalformedAppsReadAsEmpty() throws {
        XCTAssertEqual(try JSONDecoder().decode(PassItem.self, from: Data(json(raw()).utf8)).apps, [])
        var bad = raw(); bad["apps"] = "nope"
        XCTAssertEqual(try JSONDecoder().decode(PassItem.self, from: Data(json(bad).utf8)).apps, [])
    }

    func testAppIdentifierOnlyWithoutATrustedOne() throws {
        guard #available(iOS 26.2, *) else { throw XCTSkip("no .app identifiers before iOS 26.2") }
        let a = ASCredentialServiceIdentifier(identifier: app.id, type: .app, displayName: "Test Login")
        let domain = ASCredentialServiceIdentifier(identifier: "github.com", type: .domain)
        let url = ASCredentialServiceIdentifier(identifier: "https://github.com/login", type: .URL)
        XCTAssertEqual(CredentialProviderViewController.app([a]), app)
        XCTAssertNil(CredentialProviderViewController.app([a, domain]))
        XCTAssertNil(CredentialProviderViewController.app([domain, a]))
        XCTAssertNil(CredentialProviderViewController.app([url, a]))
        XCTAssertNil(CredentialProviderViewController.app([]))
        // The site route is unchanged when both are present.
        XCTAssertEqual(CredentialProviderViewController.page([a, domain])?.host, "github.com")
    }

    func testAppRankingIsLinkedLoginsOnly() {
        let logins = [
            RankInput(id: "a", vaultId: "v", title: "B linked", urls: [], apps: [app.id]),
            RankInput(id: "b", vaultId: "v", title: "A linked", urls: ["https://github.com"], apps: [app.id]),
            RankInput(id: "c", vaultId: "v", title: "Other", urls: ["https://github.com"], apps: ["io.other.app"]),
        ]
        var u = LoginUsage(vaultId: "v")
        u.record(itemId: "a", app: app)
        let rk = LoginRank.sections(logins, app: app, usage: [u])
        XCTAssertEqual(rk.best.map(\.id), ["a", "b"])   // most recently used in the app first
        XCTAssertTrue(rk.recent.isEmpty); XCTAssertTrue(rk.other.isEmpty)
        XCTAssertEqual(rk.site, "Test Login")
    }
}
