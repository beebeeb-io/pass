import Foundation
import os
import UIKit

/// Live sync (pass-live-sync 03): while the app is in the foreground and unlocked on an account, a socket to
/// `/api/v1/pass/ws` tells it when another device changed a vault; the change is pulled through the normal
/// foreground path (`AppModel.loadVaults`, a delta over `ItemCache.pull`). The token is never logged or stored here.
@MainActor
final class LiveSync {
    private static let log = Logger(subsystem: "io.beebeeb.pass", category: "live")
    /// Weak: the socket loop outlives a dropped model (tests) and then just ends.
    private weak var app: AppModel?
    private var task: URLSessionWebSocketTask?
    private var session: URLSession?
    private var loop: Task<Void, Never>?
    private var refreshTask: Task<Void, Never>?
    /// Safety net under the socket: a delta pull every `pollSeconds` while it is wanted, so a change whose event never came
    /// (socket down, event lost) still shows within seconds. Skipped while a load runs or a message is on screen.
    private var pollTask: Task<Void, Never>?
    static let pollSeconds: UInt64 = 15
    private var lastRefresh = Date.distantPast
    private var wanted = false
    private var foreground = true

    private var lifecycle: [NSObjectProtocol] = []

    init(app: AppModel) {
        self.app = app
        // Only a real background trip closes the socket. scenePhase also flips to .inactive for the Face ID sheet,
        // Notification Centre or the app switcher; that must not close, reopen and reload (pass-live-sync 18).
        let nc = NotificationCenter.default
        lifecycle = [
            nc.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.setBackground(true) }
            },
            nc.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.setBackground(false) }
            },
        ]
    }

    /// True while the socket is wanted (an account is unlocked).
    var isWanted: Bool { wanted }

    /// Account unlocked: connect (when the app is in the foreground).
    func start() { wanted = true; reconcile() }
    /// Lock, sign-out: close and forget.
    func stop() { wanted = false; reconcile() }
    func accessChanged() { reconcile() }
    /// scenePhase (App.swift): `.active` confirms the foreground; anything else is ignored, since `.inactive` is not a
    /// background trip. Going to the background is reported by `didEnterBackground` (above).
    func setForeground(_ on: Bool) { if on { setBackground(false) } }

    private func setBackground(_ bg: Bool) {
        guard foreground == bg else { return }
        foreground = !bg; reconcile()
    }

    private func reconcile() {
        if wanted && foreground, let app, !app.localUnlocked, app.stage == .unlocked, app.access.state != .offline {
            guard loop == nil else { return }
            loop = Task { [weak self] in await self?.run() }
            pollTask = Task { [weak self] in
                var waited = 0
                while !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: Self.pollSeconds * 1_000_000_000)
                    guard let self, !Task.isCancelled, let app = self.app, !app.busy else { continue }
                    // An error that is on screen may be read first, but it never ends the looking: after a minute it goes on.
                    if app.error != nil, waited < 3 { waited += 1; continue }
                    waited = 0
                    self.scheduleRefresh(reason: "poll")
                }
            }
        } else if let l = loop {
            l.cancel(); loop = nil
            pollTask?.cancel(); pollTask = nil
            refreshTask?.cancel(); refreshTask = nil
            close()
            Self.log.notice("live: close")
        }
    }

    private func close() {
        task?.cancel(with: .goingAway, reason: nil); task = nil
        session?.invalidateAndCancel(); session = nil
    }

    private func url(token: String) -> URL? {
        guard var c = URLComponents(string: AppModel.apiBase + "/v1/pass/ws") else { return nil }
        c.scheme = c.scheme == "https" ? "wss" : "ws"
        c.queryItems = [URLQueryItem(name: "token", value: token)]
        return c.url
    }

    private var delay = 1.0
    private var opened = false

    private func run() async {
        delay = 1.0
        while !Task.isCancelled {
            guard let app else { return }
            guard let token = app.appFetch.currentToken, let u = url(token: token) else {
                try? await Task.sleep(nanoseconds: 1_000_000_000); continue
            }
            // The server sends no frame of its own on connect, so "open" (and the connect refresh, which picks up the
            // changes missed while disconnected) comes from the handshake, not from the first event.
            let watch = OpenWatch()
            let s = URLSession(configuration: .ephemeral, delegate: watch, delegateQueue: nil)
            var r = URLRequest(url: u)
            URLSessionFetch.sign(&r)
            let t = s.webSocketTask(with: r)
            watch.onOpen = { [weak self] in Task { @MainActor in self?.didOpen(t) } }
            session = s; task = t; opened = false
            t.resume()
            do {
                while !Task.isCancelled {
                    let msg = try await t.receive()
                    didOpen(t)
                    if case .string(let text) = msg { handle(text) }
                    else if case .data(let data) = msg, let text = String(data: data, encoding: .utf8) { handle(text) }
                }
            } catch {
                if Task.isCancelled { return }
                Self.log.notice("live: closed, retry in \(Int(self.delay))s")
            }
            close()
            if Task.isCancelled { return }
            try? await Task.sleep(nanoseconds: UInt64((delay + Double.random(in: 0...(delay / 2))) * 1_000_000_000))
            delay = min(delay * 2, 30)
        }
    }

    private func didOpen(_ t: URLSessionWebSocketTask) {
        guard task === t, !opened else { return }
        opened = true; delay = 1
        Self.log.notice("live: open")
        scheduleRefresh(reason: "connect")
    }

    // MARK: frames

    struct Frame {
        let type: String
        let vault: String
        let revision: UInt64?
    }

    /// `{type, data: {vault_id, revision|version}, timestamp}`; anything else is ignored.
    nonisolated static func decode(_ text: String) -> Frame? {
        guard let o = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any],
              let type = o["type"] as? String, let d = o["data"] as? [String: Any],
              let vault = d["vault_id"] as? String else { return nil }
        let rev = ((d["revision"] ?? d["version"]) as? NSNumber)?.uint64Value
        return Frame(type: type, vault: vault, revision: rev)
    }

    private func handle(_ text: String) {
        guard let f = Self.decode(text) else { return }
        Self.log.notice("live: event \(f.type, privacy: .public) vault \(f.vault, privacy: .public) rev \(f.revision.map(String.init) ?? "-", privacy: .public)")
        switch f.type {
        case "pass.vault_changed":
            Task { [weak self] in
                guard let self, let app = self.app, await app.liveIsNewer(vault: f.vault, revision: f.revision) else { return }
                self.scheduleRefresh(reason: "vault \(f.vault) rev \(f.revision.map(String.init) ?? "-")")
            }
        case "pass.usage_changed":
            Task { [weak self] in
                guard let app = self?.app else { return }
                RecentUse.shared.forget(f.vault)
                await RecentUse.shared.load(app: app, vaults: [f.vault])
            }
        default: break
        }
    }

    /// One refresh per 300 ms: a burst of events shares one.
    private func scheduleRefresh(reason: String) {
        guard refreshTask == nil else { return }
        let wait = max(0, 0.3 - Date().timeIntervalSince(lastRefresh))
        refreshTask = Task { [weak self] in
            if wait > 0 { try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000)) }
            guard let self, !Task.isCancelled else { return }
            self.refreshTask = nil
            self.lastRefresh = Date()
            Self.log.notice("live: refresh \(reason, privacy: .public)")
            if reason == "poll" || reason == "connect" {
                await self.app?.freshen()   // only asks if there is news: shares one load with everybody else asking
            } else {
                // An event of another device: wait for a running freshen, then load once more so its change is never missed.
                await self.app?.waitForFreshen()
                await self.app?.loadVaults(quiet: true)
            }
        }
    }
}

/// Reports the WebSocket handshake (URLSession calls its delegate on its own queue).
private final class OpenWatch: NSObject, URLSessionWebSocketDelegate, @unchecked Sendable {
    var onOpen: (() -> Void)?
    func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didOpenWithProtocol protocol: String?) {
        onOpen?()
    }
}
