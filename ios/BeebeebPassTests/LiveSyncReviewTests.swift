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
}
