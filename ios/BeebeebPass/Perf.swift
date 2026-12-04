#if DEBUG
import Foundation
import os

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
    static func time<T>(_ name: String, _ work: () throws -> T) rethrows -> T { try work() }
    static func time<T>(_ name: String, _ work: () async throws -> T) async rethrows -> T { try await work() }
    static func startWatchdog() {}
}
#endif
