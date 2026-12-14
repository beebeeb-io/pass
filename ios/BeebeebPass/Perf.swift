import Foundation
import os

/// pass-ios-launch 90: os_signpost intervals for Instruments (points of interest, subsystem io.beebeeb.pass.timing, category launch),
/// kept in Release too (names and milliseconds only, no item data). `end` without a `begin` does nothing, so a call at the
/// list's first render costs nothing once the interval is closed. The milliseconds also go to the log as "t90 <name> ms=".
enum Signpost {
    private static let poster = OSSignposter(subsystem: "io.beebeeb.pass.timing", category: "launch")
    private static let log = Logger(subsystem: "io.beebeeb.pass.timing", category: "launch")
    private static let lock = NSLock()
    nonisolated(unsafe) private static var open: [String: (OSSignpostIntervalState, UInt64)] = [:]

    /// Names in use: "cold-start-to-list", "unlock-to-list", "item-open", "edit-save", "search-key".
    static func begin(_ name: StaticString) {
        let key = "\(name)"
        let st = poster.beginInterval(name)
        lock.lock(); open[key] = (st, DispatchTime.now().uptimeNanoseconds); lock.unlock()
    }

    static func end(_ name: StaticString) {
        let key = "\(name)"
        lock.lock(); let o = open.removeValue(forKey: key); lock.unlock()
        guard let (st, t0) = o else { return }
        poster.endInterval(name, st)
        let ms = Double(DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000
        log.notice("t90 \(key, privacy: .public) ms=\(ms, format: .fixed(precision: 1), privacy: .public)")
    }
}

#if DEBUG

/// pass-ios-items-autofill 07 measurement: milliseconds only, subsystem io.beebeeb.pass.timing, category perf.
/// A watchdog thread asks the main queue to answer every 10 ms; an answer later than 40 ms is logged as a hang with
/// the last mark, so every stall of the main thread shows with what ran around it.
enum Perf {
    nonisolated static let log = Logger(subsystem: "io.beebeeb.pass.timing", category: "perf")
    nonisolated(unsafe) private static var lastMark = "-"
    nonisolated(unsafe) static var bodies: [String: Int] = [:]
    private static let lock = NSLock()

    static func mark(_ s: String) { lock.lock(); lastMark = s; lock.unlock(); log.notice("t07 mark \(s, privacy: .public) up=\(Int(DispatchTime.now().uptimeNanoseconds / 1_000_000), privacy: .public)") }

    /// Counts a view body evaluation (called from `let _ = Perf.body("Home")`).
    @discardableResult static func body(_ name: String, _ n: Int = 0) -> Int {
        lock.lock(); bodies[name, default: 0] += 1; let c = bodies[name]!; lock.unlock()
        log.notice("t07 body \(name, privacy: .public) n=\(c, privacy: .public) items=\(n, privacy: .public)")
        return c
    }

    /// Render-loop guard (pass-ios-items-autofill 23): a view whose body runs more than `limit` times within one second is in
    /// a feedback loop (a write during body or a subscription that republishes on resubscribe). Debug builds stop there,
    /// so the loop shows as a crash with its stack instead of a spinner that never ends.
    nonisolated(unsafe) private static var loopWindows: [String: (start: UInt64, count: Int)] = [:]
    nonisolated(unsafe) static var loopTripped: (String) -> Void = { name in
        log.fault("t07 render loop \(name, privacy: .public)")
        assertionFailure("render loop: \(name) body ran more than \(loopLimit) times in one second")
    }
    static let loopLimit = 300
    @discardableResult static func loopCheck(_ name: String, now: UInt64 = DispatchTime.now().uptimeNanoseconds) -> Bool {
        lock.lock()
        var w = loopWindows[name] ?? (now, 0)
        if now &- w.start > 1_000_000_000 { w = (now, 0) }
        w.count += 1
        loopWindows[name] = w
        lock.unlock()
        guard w.count == loopLimit + 1 else { return false }
        loopTripped(name)
        return true
    }

    static func time<T>(_ name: String, _ work: () throws -> T) rethrows -> T {
        let t0 = DispatchTime.now().uptimeNanoseconds
        defer { log.notice("t07 span \(name, privacy: .public) ms=\(Double(DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000, format: .fixed(precision: 1), privacy: .public) main=\(Thread.isMainThread, privacy: .public)") }
        return try work()
    }

    static func time<T>(_ name: String, _ work: () async throws -> T) async rethrows -> T {
        let t0 = DispatchTime.now().uptimeNanoseconds
        defer { log.notice("t07 span \(name, privacy: .public) ms=\(Double(DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000, format: .fixed(precision: 1), privacy: .public)") }
        return try await work()
    }

    nonisolated(unsafe) private static var started = false
    static func startWatchdog() {
        guard !started else { return }
        started = true
        Thread.detachNewThread {
            while true {
                let sent = DispatchTime.now().uptimeNanoseconds
                let sem = DispatchSemaphore(value: 0)
                DispatchQueue.main.async { sem.signal() }
                sem.wait()
                let ms = Double(DispatchTime.now().uptimeNanoseconds - sent) / 1_000_000
                if ms > 40 {
                    lock.lock(); let m = lastMark; lock.unlock()
                    log.notice("t07 hang ms=\(Int(ms), privacy: .public) after=\(m, privacy: .public)")
                }
                Thread.sleep(forTimeInterval: 0.01)
            }
        }
    }
}
#else
enum Perf {
    static func mark(_ s: String) {}
    @discardableResult static func body(_ name: String, _ n: Int = 0) -> Int { 0 }
    @discardableResult static func loopCheck(_ name: String) -> Bool { false }
    static func time<T>(_ name: String, _ work: () throws -> T) rethrows -> T { try work() }
    static func time<T>(_ name: String, _ work: () async throws -> T) async rethrows -> T { try await work() }
    static func startWatchdog() {}
}
#endif
