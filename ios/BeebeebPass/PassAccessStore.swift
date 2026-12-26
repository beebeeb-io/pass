import Combine
import Foundation
import os

/// What the app shows of `PassKnown`: the plan state the server last said, the offline case, and the hour the server
/// opens the reads of an exported copy. The nonisolated part is read by `URLSessionFetch` on the thread of a request.
@MainActor final class PassAccessStore: ObservableObject {
    static let shared = PassAccessStore()

    /// nil: nobody said it (older server): works as full.
    @Published private(set) var state: PassState?
    @Published private(set) var syncEndsAt: String?
    /// Offline, and no vault has a copy here; memory only.
    @Published var noCopy = false
    /// The state is another one.
    var changed: (() -> Void)?
    var refusal: (() -> Void)?

    private init() {}

    /// Read by `stops`, `refused`, `readsOpen`, `allowsWrites` and the published side, on any thread.
    fileprivate struct Live {
        var following = false
        var local = false   // the offline vault is open: no plan counts there
        var state: PassState?
        var readsUntil: ContinuousClock.Instant?
    }

    func reload() { take(PassKnown.load()) }

    /// The answer of `applePlanState()`: `"pass": {"state", "sync_ends_at"}` or null.
    func heard(_ planJson: String) {
        guard let d = planJson.data(using: .utf8), let obj = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any] else { return }
        if let pass = obj["pass"] as? [String: Any] {
            let st: PassState
            switch pass["state"] as? String {
            case "full": st = .full
            case "offline": st = .offline
            default: st = .readOnly
            }
            let a = PassAccess(state: st, syncEndsAt: pass["sync_ends_at"] as? String)
            PassKnown.save(a)
            take(a)
        } else {
            guard !AppModel.noPlan(planJson) else { return }
            PassKnown.save(nil)
            take(nil)
        }
    }

    /// Sign-out, Go offline: all nil/false, `wasEnded = false`, no `changed`.
    func forget() {
        state = nil
        syncEndsAt = nil
        noCopy = false
        accessLive.withLock { $0.state = nil; $0.readsUntil = nil }
        Self.wasEnded = false
    }

    private func take(_ a: PassAccess?) {
        let old = state
        if old != a?.state { state = a?.state }
        if syncEndsAt != a?.syncEndsAt { syncEndsAt = a?.syncEndsAt }
        let now = a?.state
        accessLive.withLock { $0.state = now }
        if now == .readOnly || now == .offline { Self.wasEnded = true }
        if now != .offline {
            if noCopy { noCopy = false }
            accessLive.withLock { $0.readsUntil = nil }
        }
        if old != now { changed?() }
    }

    // MARK: Nonisolated side: read on the thread of a request

    /// The account of this iPhone is open: only then the two below do something.
    nonisolated static func follow(_ on: Bool) { accessLive.withLock { $0.following = on } }
    /// The offline vault is open beside a kept account: the plan does not limit its writes.
    nonisolated static func openLocal(_ on: Bool) { accessLive.withLock { $0.local = on } }

    /// True = answered here, as the server does in offline: only the lists are refused, never a write, a share or an export.
    nonisolated static func stops(_ method: String, _ path: String) -> Bool {
        let (following, state, until) = accessLive.withLock { ($0.following, $0.state, $0.readsUntil) }
        guard following, state == .offline else { return false }
        if let until, ContinuousClock.now < until { return false }
        guard method == "GET" else { return false }
        return isList(path)
    }

    /// The server refused because of the plan. Runs on the thread of the request while the session is locked: never call
    /// a session in it.
    nonisolated static func refused(_ said: PassState, _ method: String, _ path: String) {
        let (following, known) = accessLive.withLock { ($0.following, $0.state) }
        guard following else { return }
        let now: PassState = known == .offline ? .offline : said
        PassKnown.refused(now)
        var closeReads = false
        if method == "GET", isList(path), accessLive.withLock({ $0.readsUntil.map { ContinuousClock.now < $0 } ?? false }) {
            accessLive.withLock { $0.readsUntil = nil }
            closeReads = true
        }
        let nonGet = method != "GET"
        Task { @MainActor in
            let shared = PassAccessStore.shared
            let before = shared.state
            shared.reload()
            if before != shared.state || closeReads || nonGet { shared.refusal?() }
        }
    }

    /// 55 minutes from now (ContinuousClock), memory only: the server opens the reads for an hour.
    nonisolated static func openReads() { accessLive.withLock { $0.readsUntil = ContinuousClock.now.advanced(by: .seconds(55 * 60)) } }

    nonisolated static var readsOpen: Bool {
        accessLive.withLock { if let u = $0.readsUntil, ContinuousClock.now < u { return true }; return false }
    }

    /// State nil or full, or the offline vault is open.
    nonisolated static var allowsWrites: Bool {
        let (local, s) = accessLive.withLock { ($0.local, $0.state) }
        return local || s == nil || s == .full
    }

    /// A plan answer: `"pass"` there is its state `"full"`; else `!AppModel.noPlan(planJson)`.
    nonisolated static func writes(_ planJson: String) -> Bool {
        guard let d = planJson.data(using: .utf8), let obj = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any] else { return !AppModel.noPlan(planJson) }
        if let pass = obj["pass"] as? [String: Any] { return (pass["state"] as? String) == "full" }
        return !AppModel.noPlan(planJson)
    }

    /// The plan has ended and was paid again since: a copy waits for when the account is open again.
    nonisolated static var wasEnded: Bool {
        get { UserDefaults.standard.bool(forKey: "pass.plan-ended") }
        set { UserDefaults.standard.set(newValue, forKey: "pass.plan-ended") }
    }

    /// `/v1/pass/vaults`, `/v1/pass/vaults/<id>/items`, `/v1/pass/shared-items`, without the query.
    private nonisolated static func isList(_ path: String) -> Bool {
        let p = path.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? path
        if p == "/v1/pass/vaults" || p == "/v1/pass/shared-items" { return true }
        guard p.hasPrefix("/v1/pass/vaults/"), p.hasSuffix("/items") else { return false }
        let mid = p.dropFirst("/v1/pass/vaults/".count).dropLast("/items".count)
        return !mid.isEmpty && !mid.contains("/")
    }
}

/// One lock for every instance and for the static side, which the request thread reads.
private nonisolated let accessLive = OSAllocatedUnfairLock(initialState: PassAccessStore.Live())
