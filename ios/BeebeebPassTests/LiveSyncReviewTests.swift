import Combine
import Foundation
import XCTest
@testable import Beebeeb_Pass

/// pass-live-sync 18: every unlock path starts live sync and push; the silent push never uses the key past auto-lock.
@MainActor
final class LiveSyncReviewTests: XCTestCase {
    private let notUnlocked: [Stage] = [.signedOut, .localSetup(.faceId), .localLocked, .signUp, .secondFactor, .recovery,
                                        .locked, .faceIdOffer, .autofillOffer]

    func testEveryAccountPathIntoUnlockedStartsLiveAndPush() {
        for from in notUnlocked {
            XCTAssertEqual(AppModel.stageEffect(from: from, to: .unlocked, local: false), .startAccount, "\(from) -> unlocked")
        }
    }

    func testOfflineVaultStartsNothing() {
        for from in notUnlocked {
            XCTAssertEqual(AppModel.stageEffect(from: from, to: .unlocked, local: true), .none, "\(from) -> unlocked (local)")
        }
    }

    func testStayingUnlockedDoesNotRestartAndLeavingStops() {
        XCTAssertEqual(AppModel.stageEffect(from: .unlocked, to: .unlocked, local: false), .none)
        XCTAssertEqual(AppModel.stageEffect(from: .unlocked, to: .locked, local: false), .stop)
        XCTAssertEqual(AppModel.stageEffect(from: .unlocked, to: .signedOut, local: false), .stop)
        XCTAssertEqual(AppModel.stageEffect(from: .locked, to: .recovery, local: false), .none)
    }

    /// The stage itself drives it: a bare `stage = .unlocked` (as ContinueModel, unlockLinked and openAfterLink do) starts live.
    func testSettingStageStartsLiveOnTheModel() {
        let m = AppModel()
        m.stage = .locked
        XCTAssertFalse(m.live.isWanted)
        m.stage = .unlocked
        XCTAssertTrue(m.live.isWanted)
        m.stage = .locked
        XCTAssertFalse(m.live.isWanted)
    }

    /// The Drive Continue path (ContinueModel.swift) through the real model.
    func testDriveContinueStartsLive() async {
        let m = AppModel()
        m.seam = ContinueSeam(
            find: { nil },
            open: { _, _ in throw CancellationError() },
            remove: { _ in },
            isOn: { _ in true },
            detect: { _ in DriveAccount(token: "t", apiBase: URL(string: "https://api.beebeeb.io/api")!, userId: "u1") },
            email: { _ in "noor@beebeeb.io" },
            unwrap: { _ in .key([1, 2, 3]) },
            continueCall: { _, _, _, _, _ in .signedIn },
            faceIDAvailable: { true },
            persist: { _, _ in },
            openVault: {})
        await m.detectAccount()
        await m.continueAccount()
        XCTAssertEqual(m.stage, .unlocked)
        XCTAssertTrue(m.live.isWanted)
        m.stage = .signedOut
    }

    func testAutoLockDeadline() {
        let now = Date()
        XCTAssertFalse(AppModel.autoLockPassed(backgroundedAt: nil, now: now, minutes: 1), "foreground: never")
        XCTAssertFalse(AppModel.autoLockPassed(backgroundedAt: now.addingTimeInterval(-59), now: now, minutes: 1))
        XCTAssertTrue(AppModel.autoLockPassed(backgroundedAt: now.addingTimeInterval(-60), now: now, minutes: 1))
        XCTAssertTrue(AppModel.autoLockPassed(backgroundedAt: now.addingTimeInterval(-3600), now: now, minutes: 15))
    }

    /// Past the deadline a silent push locks and refreshes nothing.
    func testSilentPushPastDeadlineLocksAndSkips() async {
        let m = AppModel()
        m.stage = .unlocked   // registers the model with PushSync
        m.backgroundedAt = Date().addingTimeInterval(-Double(Prefs.autoLockMin) * 60 - 1)
        let r = await PushSync.shared.handleSilentPush()
        XCTAssertEqual(r, .noData)
        XCTAssertEqual(m.stage, .locked)
        XCTAssertFalse(m.live.isWanted)
    }

    func testSilentPushBeforeDeadlineStaysUnlocked() async {
        let m = AppModel()
        m.stage = .unlocked
        m.backgroundedAt = Date()
        _ = await PushSync.shared.handleSilentPush()
        XCTAssertEqual(m.stage, .unlocked)
        m.stage = .signedOut
    }

    func testApnsEnvNames() {
        XCTAssertEqual(PushSync.apnsEnv("production"), "production")
        XCTAssertEqual(PushSync.apnsEnv("development"), "sandbox")
        XCTAssertEqual(PushSync.apnsEnv(nil), "sandbox")
    }

    // MARK: One refresh, nothing blinks or works when nothing changed

    /// An unlocked account on a `FakePassServer` with one vault, an isolated `ItemCache.root` and AutoFill off.
    private func withAccount(_ body: (AppModel, PassSession, FakePassServer, VaultInfo) async throws -> Void) async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("p211-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let oldRoot = ItemCache.root
        ItemCache.root = dir.appendingPathComponent("item-cache")
        let oldEnabled = PasskeyIdentities.isEnabled
        PasskeyIdentities.isEnabled = { false }
        defer {
            PasskeyIdentities.isEnabled = oldEnabled
            ItemCache.root = oldRoot
            VaultIndex.shared.clear()
            try? FileManager.default.removeItem(at: dir)
        }
        let srv = FakePassServer()
        let s = try PassSession.withMasterKey(fetch: srv, masterKey: Data(0..<32))
        _ = try s.createVault(name: "One refresh", icon: "")
        let list = try Decode.vaults(try s.listVaults())
        let vault = try XCTUnwrap(list.first)
        let m = AppModel()
        m.session = s
        m.vaults = list
        m.selected = vault
        m.localUnlocked = false
        m.stage = .unlocked
        defer { m.stage = .signedOut }
        try await body(m, s, srv, vault)
    }

    private func vaultGets(_ srv: FakePassServer, after mark: Int) -> Int {
        srv.log.dropFirst(mark).filter { $0 == "GET /v1/pass/vaults" }.count
    }

    /// Two callers asking at once share one load of the vault list.
    func testTwoAsksAreOneLoad() async throws {
        try await withAccount { m, _, srv, _ in
            let mark = srv.log.count
            async let a: Void = m.freshen()
            async let b: Void = m.freshen()
            _ = await (a, b)
            XCTAssertEqual(vaultGets(srv, after: mark), 1)
        }
    }

    /// A background load never makes the screen busy.
    func testAQuietLoadIsNotBusy() async throws {
        try await withAccount { m, _, _, _ in
            var seen: [Bool] = []
            let c = m.$busy.sink { seen.append($0) }
            defer { c.cancel() }
            await m.loadVaults(quiet: true)
            XCTAssertFalse(seen.contains(true), "busy went true: \(seen)")
            XCTAssertFalse(m.busy)
        }
    }

    /// A refresh with nothing new publishes nothing.
    func testNothingNewPublishesNothing() async throws {
        try await withAccount { m, _, _, _ in
            await m.freshen()
            var fires = 0
            let c = VaultIndex.shared.objectWillChange.sink { _ in fires += 1 }
            defer { c.cancel() }
            await VaultIndex.shared.refresh(app: m)
            XCTAssertEqual(fires, 0)
        }
    }

    /// A change of another device that lands while a load is running is not left out: the event waits for it and loads again.
    func testAnEventAfterALoadBeganIsNotMissed() async throws {
        try await withAccount { m, s, srv, vault in
            let mark = srv.log.count
            let first = Task { await m.freshen() }
            var saw = false
            for _ in 0..<200 where !saw {
                saw = vaultGets(srv, after: mark) > 0
                if !saw { try? await Task.sleep(nanoseconds: 5_000_000) }
            }
            XCTAssertTrue(saw, "the load never listed the vaults")
            let new = newId()
            let json = #"{"type":"login","title":"New","created":1,"updated":1,"fields":[]}"#
            _ = try s.saveItem(vaultId: vault.id, itemId: new, itemJson: json, baseRevision: 0)
            await first.value
            await m.waitForFreshen()
            await m.loadVaults(quiet: true)
            // The load ends before the index of all vaults is read again: that pass runs behind it.
            for _ in 0..<200 where !VaultIndex.shared.all.contains(where: { $0.id == new }) { try await Task.sleep(nanoseconds: 10_000_000) }
            XCTAssertTrue(VaultIndex.shared.all.contains { $0.id == new })
        }
    }
}
