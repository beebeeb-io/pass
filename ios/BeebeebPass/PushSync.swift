import Foundation
import os
import UIKit

/// Live sync, background half (pass-live-sync 09): the APNs device token is registered with the server while an
/// account is unlocked and deleted on sign-out; a silent push brings the sealed item cache up to date so AutoFill
/// and the next open show the change. A locked app never unlocks in the background: it does nothing.
/// The token is sent through the core HTTP path (`URLSessionFetch`, the session's own bearer); nothing is stored here
/// but the APNs token (not a secret) so a sign-out after a relaunch can still delete the row.
@MainActor
final class PushSync {
    static let shared = PushSync()
    fileprivate static let log = Logger(subsystem: "io.beebeeb.pass", category: "push")
    private static let tokenKey = "bb.push.apnsToken"
    private weak var app: AppModel?
    /// What runs after a sync brought changes: rewrites the credential identities (passwords, codes, passkeys). A test swaps it.
    var afterSync: @MainActor (AppModel) async -> Void = { await $0.writeIdentitiesAfterSync() }
    private var uploaded: String?   // the token the server holds for this sign-in

    private var token: String? {
        get { UserDefaults.standard.string(forKey: Self.tokenKey) }
        set { UserDefaults.standard.set(newValue, forKey: Self.tokenKey) }
    }

    /// "sandbox" or "production", the server's names for the APNs host of this build. The aps-environment entitlement
    /// (BB_APS_ENV, Info.plist BBApsEnv) says "development" for the sandbox; the server accepts only sandbox|production.
    nonisolated static var environment: String { apnsEnv(Bundle.main.object(forInfoDictionaryKey: "BBApsEnv") as? String) }
    nonisolated static func apnsEnv(_ aps: String?) -> String { aps == "production" ? "production" : "sandbox" }

    nonisolated private static func body(_ token: String, withEnv: Bool) -> String {
        var o: [String: String] = ["token": token, "app_id": Bundle.main.bundleIdentifier ?? ""]
        if withEnv { o["env"] = environment }
        let d = (try? JSONSerialization.data(withJSONObject: o, options: [.sortedKeys])) ?? Data("{}".utf8)
        return String(decoding: d, as: UTF8.self)
    }

    // MARK: register / unregister

    /// After an account unlock (not the offline vault).
    func accountUnlocked(_ model: AppModel) {
        app = model
        UIApplication.shared.registerForRemoteNotifications()
        upload()
    }

    func didRegister(deviceToken: Data) {
        token = deviceToken.map { String(format: "%02x", $0) }.joined()
        upload()
    }

    func didFailToRegister(_ error: Error) {
        Self.log.notice("push: register failed")
    }

    private func upload() {
        guard let model = app, model.stage == .unlocked, !model.localUnlocked, let t = token, uploaded != t else { return }
        let fetch = model.appFetch
        Task {
            let ok = await Task.detached { () -> Bool in
                guard let bearer = fetch.currentToken,
                      let r = try? fetch.request(method: "PUT", path: "/v1/pass/push-device", body: Self.body(t, withEnv: true), token: bearer)
                else { return false }
                return (200..<300).contains(Int(r.status))
            }.value
            if ok { self.uploaded = t }
            Self.log.notice("push: register \(ok ? "ok" : "failed", privacy: .public)")
        }
    }

    /// Sign-out, before the bearer is revoked: removes this device's row. Best effort.
    func signingOut(fetch: URLSessionFetch) async {
        let t = token
        uploaded = nil
        guard let t else { return }
        let ok = await Task.detached { () -> Bool in
            guard let bearer = fetch.currentToken,
                  let r = try? fetch.request(method: "DELETE", path: "/v1/pass/push-device", body: Self.body(t, withEnv: false), token: bearer)
            else { return false }
            return (200..<300).contains(Int(r.status))
        }.value
        Self.log.notice("push: unregister \(ok ? "ok" : "failed", privacy: .public)")
    }

    // MARK: silent push

    /// `.newData` only when a vault revision moved; `.noData` when locked, past the auto-lock deadline, nothing new or out of time (24 s).
    func handleSilentPush() async -> UIBackgroundFetchResult {
        guard let model = app, model.stage == .unlocked, !model.localUnlocked else {
            Self.log.notice("push: silent, locked: nothing")
            return .noData
        }
        // Past the auto-lock deadline the in-memory key is not used: lock now (as the return to the foreground would) and skip.
        if model.autoLockDue {
            model.lock()
            Self.log.notice("push: silent, auto-lock passed: locked, nothing")
            return .noData
        }
        let s = model.session
        let ids = model.vaults.map(\.id)
        let deadline = Date().addingTimeInterval(24)
        let moved: Bool = await Self.within(seconds: 24) {
            var moved = false
            for id in ids {
                let shown = ItemCache.load(session: s, vaultId: id)
                guard let p = try? ItemCache.pull(session: s, vaultId: id, shown: shown) else { continue }
                if p.changed || shown?.revision != p.revision { moved = true; p.persist() }
            }
            return moved
        } ?? false
        Self.log.notice("push: silent, cache \(moved ? "updated" : "unchanged", privacy: .public)")
        // A TOTP or login added on another device must reach QuickType now, not at the next unlock (pass-ios-otp 01).
        return await finishSync(moved: moved, model: model, deadline: deadline)
    }

    /// The end of a silent-push sync: when the cache moved, rewrite the identities, then report. Split out so a test can run it.
    /// The rewrite runs under the same deadline as the sync, so the completion handler is called in about 24 s.
    func finishSync(moved: Bool, model: AppModel, deadline: Date = .now.addingTimeInterval(24)) async -> UIBackgroundFetchResult {
        if moved {
            let work = afterSync
            await withTaskGroup(of: Void.self) { g in
                g.addTask { @MainActor in await work(model) }
                g.addTask { try? await Task.sleep(for: .seconds(max(0, deadline.timeIntervalSinceNow))) }
                _ = await g.next()
                g.cancelAll()
            }
        }
        return moved ? .newData : .noData
    }

    /// Runs blocking `work` off the main actor; `nil` when it has not finished in time (it carries on, result dropped).
    nonisolated private static func within<T: Sendable>(seconds: Double, _ work: @escaping @Sendable () -> T) async -> T? {
        await withCheckedContinuation { (c: CheckedContinuation<T?, Never>) in
            let once = OSAllocatedUnfairLock(initialState: false)
            let finish: @Sendable (T?) -> Void = { v in
                let first = once.withLock { done -> Bool in if done { return false }; done = true; return true }
                if first { c.resume(returning: v) }
            }
            DispatchQueue.global(qos: .userInitiated).async { finish(work()) }
            DispatchQueue.global().asyncAfter(deadline: .now() + seconds) { finish(nil) }
        }
    }
}

private struct Handler: @unchecked Sendable { let call: (UIBackgroundFetchResult) -> Void }

extension PassAppDelegate {
    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { @MainActor in PushSync.shared.didRegister(deviceToken: deviceToken) }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        Task { @MainActor in PushSync.shared.didFailToRegister(error) }
    }

    func application(_ application: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any],
                     fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void) {
        let h = Handler(call: completionHandler)
        Task { @MainActor in h.call(await PushSync.shared.handleSilentPush()) }
    }

    #if targetEnvironment(simulator)
    /// Simulator only. `xcrun simctl push` of a content-available payload never reaches didReceiveRemoteNotification:
    /// CoreSimulatorBridge asks SpringBoard for a `background_fetch` launch (refused without the `fetch` mode: "doesn't
    /// declare the proper UIBackgroundMode") and posts the payload as a local notification that is dropped (no alert).
    /// Simulator builds declare `fetch` (project.yml post-build script); the fetch runs the same refresh. Real APNs on a
    /// device takes the method above.
    func application(_ application: UIApplication,
                     performFetchWithCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void) {
        let h = Handler(call: completionHandler)
        Task { @MainActor in
            PushSync.log.notice("push: silent via simulator fetch")
            h.call(await PushSync.shared.handleSilentPush())
        }
    }
    #endif
}
