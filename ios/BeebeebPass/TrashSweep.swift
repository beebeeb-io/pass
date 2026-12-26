import CryptoKit
import Foundation
import os
import UIKit

/// Items that have been in Trash for 30 days are deleted for good. The rule is the crate's (`PassSession.trashSweep`), the same as
/// on the desktop; this only says when it may run and what must stay, and keeps its file. It runs a moment after an account or the
/// offline vault opened, then every six hours, also over a restart of the app. In doubt nothing goes: no server time, a server's
/// time far from the clock of the iPhone, no network, an ended plan or session, a kept password that cannot be read. Nothing goes
/// while the Trash screen is open or an import runs, and an item someone asked to restore stays until it is back. An item that stays is looked at again the next time.
@MainActor
final class TrashSweep: ObservableObject {
    static let shared = TrashSweep()

    /// Goes up when something was deleted: an open Trash screen reads again.
    @Published private(set) var swept = 0

    private weak var app: AppModel?
    private var run: Run?
    private var paused = 0
    private var timer: Task<Void, Never>?
    private var front: NSObjectProtocol?
    private static let every: TimeInterval = 6 * 3600
    /// When the next one is due, per account or offline vault.
    private var next: [String: ContinuousClock.Instant] = [:]

    /// One sweep. `stop` is seen before the next few items go.
    private final class Run: Sendable {
        private let ended = OSAllocatedUnfairLock(initialState: false)
        var stopped: Bool { ended.withLock { $0 } }
        func stop() { ended.withLock { $0 = true } }
    }

    /// Asked by the crate right before every few items, off the main actor and with the session busy.
    private final class Host: TrashSweepHost, @unchecked Sendable {
        private let run: Run, offline: Bool, fetch: URLSessionFetch
        private var place: TrashWatchFile { offline ? .offline : .account }
        init(run: Run, offline: Bool, fetch: URLSessionFetch) { self.run = run; self.offline = offline; self.fetch = fetch }
        func ask() -> TrashSweepAsk? {
            guard !run.stopped, let waiting = UnsavedLogins.logins(), let asked = place.restoreAsked else { return nil }
            let server = offline ? nil : fetch.serverNowMs
            guard offline || server != nil else { return nil }
            return TrashSweepAsk(keep: Array(waiting.union(ItemInUse.ids).union(asked)), serverMs: server)
        }
    }

    /// The vaults were just loaded, from the server or the offline store.
    func opened(_ app: AppModel) {
        self.app = app
        if front == nil {
            front = NotificationCenter.default.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.look() }
            }
            timer = Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(900))
                    self?.look()
                }
            }
        }
        look()
    }

    /// A lock, a sign-out, or another vault or account takes over.
    func stop() { run?.stop() }

    /// The plan ended: the days in Trash stop counting here. Safe to repeat.
    func pauseWatch(_ app: AppModel) {
        stop()
        guard !app.localUnlocked, let owner = Self.owner(app) else { return }
        let turn = TrashWatchFile.turn
        Task.detached(priority: .utility) {
            let place: TrashWatchFile = .account
            guard let w = place.load(owner: owner) else { return }
            place.save(trashWatchPause(watch: w), owner: owner, turn: turn)
        }
    }

    /// Around work that must not have items deleted beside it (the Trash screen, a Trash action, an import, Go offline).
    func pause() { paused += 1; stop() }
    func resume() { paused -= 1; look() }

    /// A pause for as long as this lives, so a screen that goes away in any way ends it, and only once.
    final class Hold {
        @MainActor init() { TrashSweep.shared.pause() }
        deinit { Task { @MainActor in TrashSweep.shared.resume() } }
    }

    private func mayRun(_ app: AppModel) -> Bool {
        app.stage == .unlocked && app.mayWrite && !app.autoLockDue && !app.readOnly && !app.planRefused && !app.planGate && !app.upgradeResume && paused == 0
            && (app.localUnlocked || !app.sessionEnded) && app.debugStageName == nil && UIApplication.shared.isProtectedDataAvailable
    }

    private func look() {
        guard run == nil, let app, mayRun(app), let owner = Self.owner(app) else { return }
        if next[owner] == nil, let left = (app.localUnlocked ? TrashWatchFile.offline : .account).rest(owner: owner, of: Self.every) {
            next[owner] = ContinuousClock.now + .seconds(left)
        }
        if let due = next[owner], due > ContinuousClock.now { return }
        let r = Run()
        run = r
        Task {
            await sweep(app, r, owner)
            run = nil
            if r.stopped { look() }   // a lock ended it and Pass may be open again by now
        }
    }

    private func sweep(_ app: AppModel, _ r: Run, _ owner: String) async {
        let s = app.session, offline = app.localUnlocked, f = app.fetch
        try? await Task.sleep(for: .seconds(5))   // the lists come first
        guard !r.stopped, app.session === s, app.localUnlocked == offline, mayRun(app) else { return }
        let bg = BackgroundWork.begin("pass-trash-sweep")   // iOS ends an app that sleeps while it holds the store
        defer { BackgroundWork.end(bg) }
        let place: TrashWatchFile = offline ? .offline : .account, turn = TrashWatchFile.turn
        let host = Host(run: r, offline: offline, fetch: f)
        let out: TrashSweepOutcome? = await Task.detached(priority: .utility) { () -> TrashSweepOutcome? in
            // The server refuses writes without a plan; it is not even asked.
            if !offline { guard let plan = try? s.applePlanState(), PlanState.parse(plan) != nil, PassAccessStore.writes(plan) else { return nil } }
            guard let o = try? s.trashSweep(offline: offline, watch: place.load(owner: owner), host: host) else { return nil }
            if let w = o.watch { place.save(w, owner: owner, turn: turn) }
            // AutoFill's copy has them sealed until the next pull.
            if !offline { for (v, e) in Dictionary(grouping: o.erased, by: \.vaultId) { ItemCache.drop(vaultId: v, itemIds: Set(e.map(\.itemId))) } }
            return o
        }.value
        if out?.watch != nil { next[owner] = ContinuousClock.now + .seconds(Self.every) }
        else if !r.stopped { next[owner] = ContinuousClock.now + .seconds(900) }
        guard let out, !out.erased.isEmpty, app.session === s, app.stage == .unlocked else { return }
        if let p = UndoToast.shared.pending, out.erased.contains(where: { $0.itemId == p.itemId }) { UndoToast.shared.clear() }
        if app.error == nil { await app.loadItems() }   // not over a message; the list, the index of all vaults, AutoFill's copies and the QuickType identities
        swept += 1
    }

    /// Whose watch it is: the account by a hash of its address, the offline vault by the id in its root file.
    private static func owner(_ app: AppModel) -> String? {
        if app.localUnlocked {
            struct Root: Decodable { let store_id: String }
            guard let d = (try? GroupStorage.shared.read(name: "root.json")) ?? nil else { return nil }
            return (try? JSONDecoder().decode(Root.self, from: d)).map { "offline " + $0.store_id }
        }
        return "account " + SHA256.hash(data: Data((app.store.email ?? "").lowercased().utf8)).map { String(format: "%02x", $0) }.joined()
    }
}

/// What the crate counted for Trash: item ids and times, no names. One file for the account and one for the offline vault, not in a
/// backup of the iPhone. Without it every item gets its 30 days again.
enum TrashWatchFile: String, CaseIterable, Sendable {
    case account, offline

    /// `at`: when it was written, by the clock of the iPhone. Not in the file of an earlier version.
    private struct Stored: Codable { let owner: String, watch: Data; var at: Date? }

    private static let gate = NSLock()
    /// Bumped by `forget`: a sweep that began before it writes nothing.
    nonisolated(unsafe) private static var generation = 0
    static var turn: Int { gate.withLock { generation } }

    private static var folder: URL { FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("trash-watch", isDirectory: true) }
    private var url: URL { Self.folder.appendingPathComponent(rawValue + ".json") }

    private var askedURL: URL { Self.folder.appendingPathComponent(rawValue + "-restore.json") }

    /// Items someone asked to restore and that were not seen back yet, as read from the file or last written.
    nonisolated(unsafe) private static var asked: [TrashWatchFile: Set<String>] = [:]

    /// They stay in Trash, also after a lock or a restart of the app. nil: there is a list, but it cannot be read.
    var restoreAsked: Set<String>? { Self.gate.withLock { readAsked() } }

    private func readAsked() -> Set<String>? {
        if let known = Self.asked[self] { return known }
        guard FileManager.default.fileExists(atPath: askedURL.path) else { return [] }
        guard let d = try? Data(contentsOf: askedURL), let ids = try? JSONDecoder().decode(Set<String>.self, from: d) else { return nil }
        Self.asked[self] = ids
        return ids
    }

    /// Before a restore begins.
    func askRestore(_ ids: Set<String>) { changeAsked { $0.formUnion(ids) } }
    /// They are out of Trash, or deleted for good by the person.
    func restoreEnded(_ ids: Set<String>) { changeAsked { $0.subtract(ids) } }

    private func changeAsked(_ change: (inout Set<String>) -> Void) {
        Self.gate.withLock {
            guard let old = readAsked() else {
                // A list that cannot be read is not written over. Every item gets its 30 days again.
                Self.generation += 1
                try? FileManager.default.removeItem(at: url)
                return
            }
            var ids = old
            change(&ids)
            guard ids != old, let d = try? JSONEncoder().encode(ids) else { return }
            Self.asked[self] = ids
            if !Self.write(d, to: askedURL), !ids.isSubset(of: old) {
                // A full iPhone: a restart would not know the new ones, so every item gets its 30 days again. Removing needs no room.
                Self.generation += 1
                try? FileManager.default.removeItem(at: url)
            }
        }
    }

    private func stored(_ owner: String) -> Stored? {
        guard let d = try? Data(contentsOf: url), let s = try? JSONDecoder().decode(Stored.self, from: d), s.owner == owner else { return nil }
        return s
    }

    func load(owner: String) -> Data? { stored(owner)?.watch }

    /// Seconds until `every` has passed since the last sweep. nil: a sweep is due. A date ahead of the clock says nothing, so it
    /// holds nothing back.
    func rest(owner: String, of every: TimeInterval) -> TimeInterval? {
        guard let at = stored(owner)?.at else { return nil }
        let gone = Date().timeIntervalSince(at)
        return gone >= 0 && gone < every ? every - gone : nil
    }

    func save(_ watch: Data, owner: String, turn: Int) {
        guard let d = try? JSONEncoder().encode(Stored(owner: owner, watch: watch, at: Date())) else { return }
        Self.gate.withLock {
            guard turn == Self.generation else { return }
            Self.write(d, to: url)
        }
    }

    @discardableResult private static func write(_ d: Data, to url: URL) -> Bool {
        var dir = folder
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true,
                                                 attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        var v = URLResourceValues(); v.isExcludedFromBackup = true
        try? dir.setResourceValues(v)
        return (try? d.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])) != nil
    }

    /// The account left this iPhone, or the offline vault was erased, replaced or made anew.
    static func forget(_ which: [TrashWatchFile] = allCases) {
        gate.withLock {
            generation += 1
            for w in which {
                asked[w] = nil
                for u in [w.url, w.askedURL] { try? FileManager.default.removeItem(at: u) }
            }
        }
    }
}
