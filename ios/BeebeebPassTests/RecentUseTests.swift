import SwiftUI
import XCTest
@testable import Beebeeb_Pass

/// 141 (e): Home's "Recently used" is the newest of used, created or changed (web's recentAt), and a login AutoFill saved
/// while Pass was in the background is there when the person comes back. Made-up data only.
@MainActor
final class RecentUseTests: XCTestCase {
    private func row(_ id: String, created: Int64, updated: Int64) throws -> VaultItem {
        let raw: [String: Any] = ["type": "login", "title": id, "created": created, "updated": updated, "fields": []]
        return VaultItem(id: id, vaultId: "v", item: try JSONDecoder().decode(PassItem.self, from: JSONSerialization.data(withJSONObject: raw)))
    }

    func testNewNeverOpenedLoginComesBeforeAUsedOne() throws {
        let items = [try row("used", created: 1_000, updated: 1_000), try row("new", created: 9_000, updated: 9_000),
                     try row("old", created: 500, updated: 500)]
        XCTAssertEqual(RecentUse.recent(items, used: ["used": 5_000], limit: 5).map(\.id), ["new", "used", "old"])
    }

    func testTheNewestOfUsedCreatedAndChangedCounts() throws {
        let items = [try row("changed", created: 1_000, updated: 7_000), try row("used", created: 1_000, updated: 2_000),
                     try row("created", created: 6_000, updated: 0)]
        XCTAssertEqual(RecentUse.recent(items, used: ["used": 8_000, "changed": 3_000], limit: 5).map(\.id), ["used", "changed", "created"])
        XCTAssertEqual(RecentUse.recent(items, used: ["used": 8_000], limit: 2).map(\.id), ["used", "changed"])
    }

    func testItemsWithoutAnyTimeAreLeftOut() throws {
        XCTAssertEqual(RecentUse.recent([try row("none", created: 0, updated: 0)], used: [:], limit: 5).map(\.id), [])
    }

    /// Home on screen, an item written behind its back, then the return to the foreground: the list holds it, first in Recently used.
    func testComingBackReadsWhatAutoFillSaved() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("recent-" + UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir); VaultIndex.shared.clear() }
        let s = try PassSession.localCreate(storage: GroupStorage(root: dir), fetch: URLSessionFetch(base: "http://localhost:1"),
                                            password: "recent-use-pw-1234", nowMs: 0)
        let vault = try XCTUnwrap(try Decode.vaults(try s.listVaults()).first)
        func save(_ title: String, at: Int64) throws -> String {
            let id = newId()
            let raw: [String: Any] = ["type": "login", "title": title, "created": at, "updated": at, "fields": []]
            _ = try s.saveItem(vaultId: vault.id, itemId: id, itemJson: XCTUnwrap(PasskeyModel.json(raw)), baseRevision: 0)
            return id
        }
        _ = try save("Old", at: 1_000)
        let app = AppModel()
        app.session = s; app.localUnlocked = true; app.vaults = [vault]; app.selected = vault; app.stage = .unlocked
        VaultIndex.shared.clear()
        await VaultIndex.shared.refresh(app: app)
        XCTAssertEqual(VaultIndex.shared.all.map(\.item.title), ["Old"])

        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let w = UIWindow(windowScene: scene)
        let router = PassRouter()
        w.rootViewController = UIHostingController(rootView: Themed { NavigationStack { HomeView(router: router, memory: router.memory(.home)) } }
            .environment(\.appHandle, AppHandle(model: app)).environmentObject(app).environmentObject(router)
            .environmentObject(VaultIndex.shared).environmentObject(HealthStore.shared).environmentObject(AutoFillStatus.shared))
        w.makeKeyAndVisible()
        defer { w.isHidden = true; w.rootViewController = nil }
        try await Task.sleep(for: .seconds(1))

        let new = try save("New", at: 9_000)
        NotificationCenter.default.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        for _ in 0..<60 where VaultIndex.shared.all.count < 2 { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertEqual(RecentUse.recent(VaultIndex.shared.all, used: RecentUse.shared.used, limit: 5).first?.id, new)
    }
}
