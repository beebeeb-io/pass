import Foundation
import os
import SwiftUI
import UIKit

/// pass-ios-launch 100: a launch-argument script for the Instruments recording, so no XCUITest is attached (its taps make the
/// app build the whole accessibility tree on the main thread, a quarter of the earlier samples).
/// Inert unless the bundle is the TEST variant (io.beebeeb.pass.ios.test) AND the argument -BBPerfScript is given; the prod
/// app never runs it. Throwaway offline vault, password below, no real data. Milliseconds and step names only are logged.
///   -BBPerfScript seed  -BBPerfCount 1243   makes the offline vault with that many items, then exits.
///   -BBPerfScript run   [-BBPerfDelay 6]    unlocks with the password (the real unlock path), then, after the delay:
///        step "item-open" (the list's row selected as a tap does, then back), step "search-open" (the search tab selected).
/// Each step is an os_signpost interval of category "perfscript" (subsystem io.beebeeb.pass.timing).
enum LaunchScript {
    static let testBundle = "io.beebeeb.pass.ios.test"
    static let password = "perf-pw-1234"
    static let selectTab = Notification.Name("BBLaunchScriptSelectTab")
    private static let poster = OSSignposter(subsystem: "io.beebeeb.pass.timing", category: "perfscript")
    private static let log = Logger(subsystem: "io.beebeeb.pass.timing", category: "perfscript")

    static var mode: String? {
        guard Bundle.main.bundleIdentifier == testBundle else { return nil }
        return UserDefaults.standard.string(forKey: "BBPerfScript")
    }

    @MainActor static func runIfRequested(_ app: AppModel) async {
        guard let mode else { return }
        if mode == "seed" {
            // A plain dispatch thread, not a Swift task: the detached-task form never started in the Release build.
            DispatchQueue.global(qos: .userInitiated).async { seedSync(); exit(0) }
            return
        }
        guard mode == "run" else { return }
        let delay = UserDefaults.standard.double(forKey: "BBPerfDelay")
        _ = await app.localUnlockPassword(password)
        guard app.stage == .unlocked else { log.notice("perf unlock FAILED"); return }
        try? await Task.sleep(for: .seconds(delay > 0 ? delay : 6))
        await step("item-open") {
            Signpost.begin("item-open")   // the tap's own begin (HomeView's TapGesture does not fire for a scripted selection)
            selectFirstRow()
            try? await Task.sleep(for: .seconds(2))
        }
        popBack()
        try? await Task.sleep(for: .seconds(2))
        await step("search-open") {
            watchFocus()
            NotificationCenter.default.post(name: selectTab, object: MainTab.search.rawValue)
            try? await Task.sleep(for: .seconds(4))
        }
        log.notice("perf done")
    }

    /// pass-ios-launch 104: milliseconds from the tab selection to the search field's first edit and to the keyboard.
    @MainActor private static func watchFocus() {
        let t0 = DispatchTime.now().uptimeNanoseconds
        for name in [UITextField.textDidBeginEditingNotification, UIResponder.keyboardDidShowNotification] {
            var token: NSObjectProtocol?
            token = NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { n in
                let ms = (DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000
                log.notice("perf focus \(n.name.rawValue, privacy: .public) ms=\(ms, privacy: .public)")
                if let token { NotificationCenter.default.removeObserver(token) }
            }
        }
    }

    @MainActor private static func step(_ name: StaticString, _ body: () async -> Void) async {
        let st = poster.beginInterval(name)
        let t0 = DispatchTime.now().uptimeNanoseconds
        await body()
        poster.endInterval(name, st)
        let key = "\(name)"
        log.notice("perf step \(key, privacy: .public) wall ms=\((DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000, privacy: .public)")
    }

    private static func seedSync() {
        let n = max(UserDefaults.standard.integer(forKey: "BBPerfCount"), 5)
        let ok: Bool = ({
            do {
                let exists = localExists(storage: GroupStorage.shared)
                if !exists {
                    let s = try PassSession.localCreate(storage: GroupStorage.shared, fetch: URLSessionFetch(base: "http://localhost:1"), password: password, nowMs: 0)
                    let rows = (try JSONSerialization.jsonObject(with: Data(try s.listVaults().utf8)) as? [[String: Any]]) ?? []
                    guard let vid = rows.first?["id"] as? String else { return false }
                    let now = Int64(Date().timeIntervalSince1970 * 1000)
                    func f(_ n: String, _ k: String, _ v: String) -> String { "{\"id\":\"\(newId())\",\"name\":\"\(n)\",\"kind\":\"\(k)\",\"value\":\"\(v)\"}" }
                    for i in 0..<n {
                        let host = "site\(i % 400).example\(i % 7).com"
                        let totp = i % 9 == 0 ? "\"totp\":\"JBSWY3DPEHPK3PXP\"," : ""
                        let j = "{\"v\":2,\"type\":\"login\",\"title\":\"Seed login \(i) \(host)\",\"fields\":[\(f("username", "text", "user\(i)@example.com")),\(f("password", "hidden", "pw-\(i)-Zk3q9x"))],\"urls\":[\"\(host)\"],\(totp)\"notes\":\"seeded\",\"tags\":[],\"favorite\":false,\"pinned\":false,\"passkeys\":[],\"attachments\":[],\"created\":\(now - 86_400_000 * 30),\"updated\":\(now - Int64(i) * 1000)}"
                        _ = try s.saveItem(vaultId: vid, itemId: newId(), itemJson: j, baseRevision: 0)
                    }
                }
                return true
            } catch { return false }
        })()
        log.notice("perf seed ok=\(ok, privacy: .public)")
    }

    // MARK: UIKit helpers: the same selection path a finger takes, without the accessibility tree.

    @MainActor private static func allViews(_ v: UIView) -> [UIView] { [v] + v.subviews.flatMap(allViews) }

    @MainActor private static var windows: [UIWindow] {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
    }

    /// Selects the 3rd visible row of the front list (the first rows sit under the title and account menu).
    @MainActor private static func selectFirstRow() {
        for w in windows {
            for v in allViews(w) {
                guard let cv = v as? UICollectionView, cv.window != nil, !cv.isHidden, cv.bounds.width > 100 else { continue }
                let ips = cv.indexPathsForVisibleItems.sorted()
                guard ips.count > 3 else { continue }
                let ip = ips[3]
                cv.selectItem(at: ip, animated: true, scrollPosition: [])
                cv.delegate?.collectionView?(cv, didSelectItemAt: ip)
                log.notice("perf selected row \(ip.item, privacy: .public)")
                return
            }
        }
        log.notice("perf no list found")
    }

    @MainActor private static func popBack() {
        for w in windows {
            for v in allViews(w) {
                var r: UIResponder? = v
                while let x = r { if let nav = x as? UINavigationController, nav.viewControllers.count > 1 { nav.popViewController(animated: true); return }; r = x.next }
            }
        }
    }
}
