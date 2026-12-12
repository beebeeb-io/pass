import XCTest
@testable import Beebeeb_Pass

/// pass-ios-app-autofill 03: a save request from an app with no website saves or updates against that app. Made-up data only.
final class AutoFillSaveAppTests: XCTestCase {
    private let app = AppPage(id: "TEAM123.com.example.app", name: "Example")
    private func login(_ id: String, user: String, password: String, apps: [String], urls: [String] = []) -> AFItem {
        AFItem(id: id, title: id, user: user, password: password, urls: urls, vaultId: "v", hasCode: false, apps: apps)
    }

    func testSameUserNameInLinkedLoginChoosesUpdate() {
        let a = login("a", user: "ann@example.com", password: "old", apps: [app.id])
        let other = login("b", user: "ann@example.com", password: "x", apps: ["OTHER.app"])
        let m = AutoFillModel.appSaveMatches([a, other], app: app)
        XCTAssertEqual(m.map(\.id), ["a"])
        XCTAssertEqual(AutoFillModel.saveChoice(matches: m, user: "ann@example.com", password: "new"), .confirm(a))
    }

    func testNoUserNameAndOneLinkedLoginIsThatLogin() {
        let a = login("a", user: "ann", password: "old", apps: [app.id])
        XCTAssertEqual(AutoFillModel.saveChoice(matches: AutoFillModel.appSaveMatches([a], app: app), user: "", password: "new"), .confirm(a))
    }

    func testNewUserNameIsANewLoginNotAnUpdate() {
        let a = login("a", user: "ann", password: "old", apps: [app.id])
        XCTAssertEqual(AutoFillModel.saveChoice(matches: AutoFillModel.appSaveMatches([a], app: app), user: "bob", password: "pw"), .new)
    }

    func testNewLoginHoldsTheAppAndNoWebsite() {
        let req = AFSaveRequest(user: "bob", password: "pw", title: nil)
        let item = AutoFillModel.newLoginItem(req: req, page: SitePage(host: "", path: ""), app: app, now: 5)
        XCTAssertEqual(item["urls"] as? [String], [])
        let apps = item["apps"] as? [[String: Any]]
        XCTAssertEqual(apps?.count, 1)
        XCTAssertEqual(apps?.first?["id"] as? String, app.id)
        XCTAssertEqual(apps?.first?["name"] as? String, "Example")
        XCTAssertEqual(item["title"] as? String, "Example")
    }

    func testTitleOrderAndEmptyName() {
        let page = SitePage(host: "", path: "")
        let titled = AutoFillModel.newLoginItem(req: AFSaveRequest(user: "", password: "p", title: "Mine"), page: page,
                                                                   app: app, now: 1)
        XCTAssertEqual(titled["title"] as? String, "Mine")
        let bare = AutoFillModel.newLoginItem(req: AFSaveRequest(user: "", password: "p", title: nil), page: page,
                                                                 app: AppPage(id: "x.y", name: ""), now: 1)
        XCTAssertEqual(bare["title"] as? String, String(localized: "Login"))
        XCTAssertEqual((bare["apps"] as? [[String: Any]])?.first?["name"] as? String, "")
    }

    func testDomainSaveIsUnchanged() {
        let req = AFSaveRequest(user: "bob", password: "pw", title: nil)
        let item = AutoFillModel.newLoginItem(req: req, page: SitePage(host: "example.com", path: ""), now: 5)
        XCTAssertEqual(item["title"] as? String, "example.com")
        XCTAssertEqual((item["urls"] as? [String])?.count, 1)
        XCTAssertNil(item["apps"])
    }
}
