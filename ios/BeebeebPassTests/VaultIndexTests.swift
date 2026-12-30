import XCTest
@testable import Beebeeb_Pass

/// pass-ios-design-1pw 01: decrypted items must not outlive a lock. `VaultIndex.clear()` (called by lock and sign-out)
/// empties every list and search result, and `HealthStore.clear()` drops the report.
@MainActor
final class VaultIndexTests: XCTestCase {
    private func item(_ id: String, vault: String, title: String, favorite: Bool = false, created: Int64 = 1) throws -> VaultItem {
        let j = #"{"type":"login","title":"\#(title)","created":\#(created),"updated":\#(created),"favorite":\#(favorite),"tags":["work"],"fields":[{"id":"u","name":"username","kind":"text","value":"alex@example.com"}]}"#
        return VaultItem(id: id, vaultId: vault, item: try JSONDecoder().decode(PassItem.self, from: Data(j.utf8)))
    }

    private func filled() throws -> VaultIndex {
        let a = VaultInfo(id: "va", name: "Personal", icon: "home", color: "vault-5", revision: 3)
        let b = VaultInfo(id: "vb", name: "Work", icon: "work")
        let held: [String: VaultIndex.Held] = [
            "va": .init(revision: 3, items: [try item("i1", vault: "va", title: "GitLab", favorite: true, created: 10),
                                            try item("i2", vault: "va", title: "Starlink", created: 30)]),
            "vb": .init(revision: 1, items: [try item("i3", vault: "vb", title: "Sonarr", created: 20)]),
        ]
        let x = VaultIndex()
        x.scope = .all
        x.publish(VaultIndex.build(vaults: [a, b], held: held))
        return x
    }

    func testFilledIndexReads() throws {
        let x = try filled()
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3", "i2"])   // by title
        XCTAssertEqual(x.favorites.map(\.id), ["i1"])
        XCTAssertEqual(x.recentlyAdded(limit: 2).map(\.id), ["i2", "i3"])
        XCTAssertEqual(x.count(vault: "va"), 2)
        XCTAssertEqual(x.typeCounts(.all)["login"], 3)
        XCTAssertEqual(x.search("star", types: [], hasCode: false).map(\.id), ["i2"])
        XCTAssertEqual(x.search("WORK alex", types: ["login"], hasCode: false).count, 3)   // tags and user name, case blind
        XCTAssertEqual(x.vault(of: x.item(id: "i3")!)?.name, "Work")
        x.scope = .vault("vb")
        XCTAssertEqual(x.inScope.map(\.id), ["i3"])
        XCTAssertTrue(x.favorites.isEmpty)
        x.scope = .all
    }

    private func login(_ id: String, _ title: String, user: String? = nil, urls: [String] = [], notes: String = "") throws -> VaultItem {
        let f = user.map { #"[{"id":"u","name":"username","kind":"text","value":"\#($0)"}]"# } ?? "[]"
        let u = urls.map { "\"\($0)\"" }.joined(separator: ",")
        let j = #"{"type":"login","title":"\#(title)","created":1,"updated":1,"urls":[\#(u)],"notes":"\#(notes)","fields":\#(f)}"#
        return VaultItem(id: id, vaultId: "va", item: try JSONDecoder().decode(PassItem.self, from: Data(j.utf8)))
    }

    /// pass-ios-launch 109: title, host (with port) and user name rank above a website's path and query, and those above notes.
    func testSearchRanksHostAndTitleAbovePathAndNotes() throws {
        let items = [
            try login("a", "Airbnb", user: "a@x.io", urls: ["https://www.airbnb.nl/login?continue=https://accounts.google.com"]),
            try login("b", "Termius", urls: ["https://account.termius.com/login?next=google"]),
            try login("c", "Zed note", user: "z@x.io", urls: ["https://zed.io"], notes: "Sign in with Google"),
            try login("d", "Mail", user: "me@google.com", urls: ["https://mail.example"]),
            try login("e", "Google", urls: []),
            try login("f", "Accounts", user: "f@x.io", urls: ["https://accounts.google.com"]),
            try login("g", "Local", user: "l@x.io", urls: ["http://localhost:3001/app"]),
        ]
        let x = VaultIndex()
        x.scope = .all
        x.publish(VaultIndex.build(vaults: [VaultInfo(id: "va", name: "Personal", icon: "home")], held: ["va": .init(revision: 1, items: items)]))
        let hits = x.hits("google", types: [], hasCode: false)
        XCTAssertEqual(hits.map(\.tier), [0, 0, 0, 1, 1, 2])
        XCTAssertEqual(Set(hits.prefix(3).map(\.row.id)), ["d", "e", "f"])
        XCTAssertEqual(Set(hits.dropFirst(3).prefix(2).map(\.row.id)), ["a", "b"])
        XCTAssertEqual(hits.last?.row.id, "c"); XCTAssertEqual(hits.last?.via, "Notes")
        XCTAssertEqual(x.hits("localhost:3001", types: [], hasCode: false).first?.tier, 0)
        XCTAssertEqual(VaultIndex.hostPort("https://www.Airbnb.nl:8443/login?x=1"), "airbnb.nl:8443")
    }

    /// The row's second line is the user name or email; the host only without one.
    func testRowSubtitleIsUsernameThenHost() throws {
        XCTAssertEqual(try login("a", "G", user: "me@x.io", urls: ["https://accounts.google.com"]).subtitle, "me@x.io")
        XCTAssertEqual(try login("b", "G", urls: ["https://www.accounts.google.com/x"]).subtitle, "accounts.google.com")
    }

    /// The Passkeys count is the chip's rule: a type "passkey" item with an empty passkeys list counts, once.
    func testPasskeyCountIncludesTypePasskeyWithEmptyList() throws {
        let j = #"{"type":"passkey","title":"Bare","created":1,"updated":1,"favorite":false,"tags":[],"fields":[]}"#
        let bare = VaultItem(id: "p1", vaultId: "va", item: try JSONDecoder().decode(PassItem.self, from: Data(j.utf8)))
        let x = VaultIndex()
        x.scope = .all
        x.publish(VaultIndex.build(vaults: [VaultInfo(id: "va", name: "Personal", icon: "home")], held: ["va": .init(revision: 1, items: [bare])]))
        XCTAssertTrue(bare.item.passkeys.isEmpty)
        XCTAssertEqual(x.typeCounts(.all)["passkey"], 1)
        XCTAssertEqual(x.all.filter { $0.item.hasPasskey }.count, 1)
    }

    private func republish(_ x: VaultIndex, vaRevision: UInt64 = 3, va: [VaultItem], vb: [VaultItem] = []) throws {
        let a = VaultInfo(id: "va", name: "Personal", icon: "home", color: "vault-5", revision: vaRevision)
        let b = VaultInfo(id: "vb", name: "Work", icon: "work")
        var held: [String: VaultIndex.Held] = ["va": .init(revision: vaRevision, items: va)]
        if !vb.isEmpty { held["vb"] = .init(revision: 1, items: vb) }
        x.publish(VaultIndex.build(vaults: vb.isEmpty ? [a] : [a, b], held: held))
    }

    func testAWrittenRowStandsInItsPlace() throws {
        let x = try filled()
        x.take(vault: "va", id: "i2", item: try item("i2", vault: "va", title: "Zeta"), revision: 4)
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3", "i2"])   // GitLab, Sonarr, Zeta
        XCTAssertEqual(x.item(id: "i2")?.item.title, "Zeta")
        XCTAssertEqual(x.search("zeta", types: [], hasCode: false).map(\.id), ["i2"])
        XCTAssertTrue(x.search("starlink", types: [], hasCode: false).isEmpty)
        XCTAssertEqual(x.count(vault: "va"), 2)
        x.take(vault: "va", id: "i0", item: try item("i0", vault: "va", title: "Atom"), revision: 4)
        XCTAssertEqual(x.all.map(\.id), ["i0", "i1", "i3", "i2"])
        XCTAssertEqual(x.count(vault: "va"), 3)
        XCTAssertEqual(x.search("atom", types: [], hasCode: false).map(\.id), ["i0"])
    }

    func testAnOlderPullDoesNotPutTheOldRowBack() throws {
        let x = try filled()
        x.take(vault: "va", id: "i2", item: try item("i2", vault: "va", title: "Zeta"), revision: 4)
        let old = try item("i2", vault: "va", title: "Starlink", created: 30)
        try republish(x, va: [try item("i1", vault: "va", title: "GitLab", favorite: true, created: 10), old],
                      vb: [try item("i3", vault: "vb", title: "Sonarr", created: 20)])
        XCTAssertEqual(x.item(id: "i2")?.item.title, "Zeta")
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3", "i2"])
        XCTAssertEqual(x.withOwn("va", 3, [old]).map(\.item.title), ["Zeta"])
    }

    func testANewerPullWins() throws {
        let x = try filled()
        x.take(vault: "va", id: "i2", item: try item("i2", vault: "va", title: "Zeta"), revision: 4)
        let server = try item("i2", vault: "va", title: "From server", created: 30)
        try republish(x, vaRevision: 5, va: [try item("i1", vault: "va", title: "GitLab", favorite: true, created: 10), server],
                      vb: [try item("i3", vault: "vb", title: "Sonarr", created: 20)])
        XCTAssertEqual(x.item(id: "i2")?.item.title, "From server")
        XCTAssertEqual(x.withOwn("va", 5, [server]).map(\.item.title), ["From server"])
        // The write is forgotten: a list of an older revision is nothing it holds back any more.
        try republish(x, va: [try item("i1", vault: "va", title: "GitLab", favorite: true, created: 10),
                              try item("i2", vault: "va", title: "Starlink", created: 30)],
                      vb: [try item("i3", vault: "vb", title: "Sonarr", created: 20)])
        XCTAssertEqual(x.item(id: "i2")?.item.title, "Starlink")
    }

    func testATrashedRowStaysAwayUntilThePullKnows() throws {
        let x = try filled()
        x.take(vault: "va", id: "i2", item: nil, revision: 4)
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3"])
        XCTAssertEqual(x.count(vault: "va"), 1)
        XCTAssertTrue(x.search("starlink", types: [], hasCode: false).isEmpty)
        let gitlab = try item("i1", vault: "va", title: "GitLab", favorite: true, created: 10)
        let starlink = try item("i2", vault: "va", title: "Starlink", created: 30)
        let sonarr = try item("i3", vault: "vb", title: "Sonarr", created: 20)
        try republish(x, va: [gitlab, starlink], vb: [sonarr])   // a pull that began before the trash
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3"])
        try republish(x, vaRevision: 4, va: [gitlab], vb: [sonarr])   // the pull that reaches the trash's revision
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3"])
        try republish(x, vaRevision: 5, va: [gitlab, starlink], vb: [sonarr])
        XCTAssertEqual(x.all.map(\.id), ["i1", "i3", "i2"])
    }

    func testLockDropsWrittenRows() throws {
        let x = try filled()
        x.take(vault: "va", id: "i0", item: try item("i0", vault: "va", title: "Atom"), revision: 4)
        XCTAssertEqual(x.all.map(\.id), ["i0", "i1", "i3", "i2"])
        x.clear()
        XCTAssertTrue(x.all.isEmpty)
        try republish(x, va: [try item("i1", vault: "va", title: "GitLab", favorite: true, created: 10)])
        XCTAssertEqual(x.all.map(\.id), ["i1"])
    }

    func testClearDropsEveryDecryptedItem() throws {
        let x = try filled()
        XCTAssertFalse(x.all.isEmpty); XCTAssertFalse(x.search("g", types: [], hasCode: false).isEmpty)
        x.clear()
        XCTAssertTrue(x.all.isEmpty)
        XCTAssertTrue(x.vaults.isEmpty)
        XCTAssertTrue(x.favorites.isEmpty)
        XCTAssertTrue(x.inScope.isEmpty)
        XCTAssertTrue(x.recentlyAdded(limit: 10).isEmpty)
        XCTAssertTrue(x.search("", types: [], hasCode: false).isEmpty)
        XCTAssertTrue(x.search("gitlab", types: [], hasCode: false).isEmpty)
        XCTAssertNil(x.item(id: "i1"))
        XCTAssertEqual(x.count(vault: "va"), 0)
    }

    func testLockClearsTheSharedStores() throws {
        let x = VaultIndex.shared
        x.publish(try filled().snapshotForTest())
        HealthStore.shared.summary = HealthSummary(json: #"{"weak":[{"item_id":"i1"}],"reused":[],"old":[]}"#)
        HealthStore.shared.checkedAt = Date()
        let app = AppModel()
        app.lock()
        XCTAssertTrue(x.all.isEmpty); XCTAssertTrue(x.vaults.isEmpty); XCTAssertTrue(x.favorites.isEmpty)
        XCTAssertNil(HealthStore.shared.summary); XCTAssertNil(HealthStore.shared.checkedAt)
    }

    func testHealthStoreClearDropsTheSummary() {
        let h = HealthStore()
        h.summary = HealthSummary(json: #"{"weak":[{"item_id":"a"},{"item_id":"b"}],"breached":1}"#)
        h.checkedAt = Date()
        XCTAssertEqual(h.summary?.count("weak"), 2)
        h.clear()
        XCTAssertNil(h.summary); XCTAssertNil(h.checkedAt)
    }

    func testScoreCountsBreached() {
        let s = HealthSummary(json: #"{"weak":[{"item_id":"a"}],"breached":[{"item_id":"b"}]}"#)
        XCTAssertEqual(HealthScore.score(s, logins: 10), 90)
        XCTAssertEqual(HealthScore.score(HealthSummary(json: "{}"), logins: 0), 100)
    }

    func testStyleFallbacks() {
        XCTAssertEqual(VaultColor.of(VaultInfo(id: "v", name: "n", icon: nil, color: "")), .vault1)
        XCTAssertEqual(VaultColor.of(VaultInfo(id: "v", name: "n", icon: nil, color: "vault-7")), .vault7)
        XCTAssertEqual(VaultIcon.of(VaultInfo(id: "v", name: "n", icon: "rocket")), .vault)
        XCTAssertEqual(VaultIcon.of(VaultInfo(id: "v", name: "n", icon: "shield")), .shield)
        XCTAssertEqual(ItemMonogram.letters("nl.pandora.net"), "NP")
        XCTAssertEqual(ItemMonogram.letters("GitLab"), "GL")
    }

    func testDecodesVaultColorAndRevision() throws {
        let v = try Decode.vaults(#"[{"id":"v","role":"owner","revision":7,"name":"P","icon":"home","color":"vault-3"}]"#)
        XCTAssertEqual(v.first?.color, "vault-3"); XCTAssertEqual(v.first?.revision, 7)
        let old = try JSONDecoder().decode(PassItem.self, from: Data(#"{"type":"note","title":"x","created":0,"updated":0}"#.utf8))
        XCTAssertFalse(old.favorite); XCTAssertEqual(old.tags, [])
    }
}

private extension VaultIndex {
    func snapshotForTest() -> Built {
        VaultIndex.build(vaults: vaults, held: Dictionary(uniqueKeysWithValues: vaults.map { v in
            (v.id, Held(revision: 0, items: all.filter { $0.vaultId == v.id }))
        }))
    }
}
