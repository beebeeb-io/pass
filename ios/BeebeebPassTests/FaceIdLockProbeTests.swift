import XCTest
import LocalAuthentication
@testable import Beebeeb_Pass

private final class Once: @unchecked Sendable {
    let l = NSLock(); var done = false
    func take() -> Bool { l.lock(); defer { l.unlock() }; if done { return false }; done = true; return true }
}

/// Probe + regression for "unlock without a Face ID match" (pass-ios-launch 51/52). Simulator only.
/// PROBE_LOG (env, a file path) gets one line per event; a host script sends the simctl biometric events when it
/// sees a "WAIT <name>" line. Without PROBE_LOG the probe is skipped.
final class FaceIdLockProbeTests: XCTestCase {
    private let ks = KeyStore()
    private var logPath: String { ProcessInfo.processInfo.environment["PROBE_LOG"] ?? "" }
    private func log(_ s: String) {
        guard let h = FileHandle(forWritingAtPath: logPath) else { return }
        h.seekToEndOfFile(); h.write(Data((s + "\n").utf8)); try? h.close()
    }
    override func setUpWithError() throws {
        #if targetEnvironment(simulator)
        try XCTSkipIf(logPath.isEmpty, "probe only with PROBE_LOG")
        ks.wipe()
        #else
        throw XCTSkip("simulator only")
        #endif
    }
    override func tearDown() {
        #if targetEnvironment(simulator)
        if !logPath.isEmpty { ks.wipe() }
        #endif
    }

    /// Runs `work` and reports whether it finished inside `seconds`. The work is left running when the time is up
    /// (an LAContext evaluation cannot be cancelled), so this never waits for it.
    private func race<T: Sendable>(_ seconds: Double, _ work: @escaping @Sendable () async -> T) async -> T? {
        let once = Once()
        return await withCheckedContinuation { (k: CheckedContinuation<T?, Never>) in
            Task.detached { let r = await work(); if once.take() { k.resume(returning: r) } }
            Task.detached { try? await Task.sleep(nanoseconds: UInt64(seconds * 1e9)); if once.take() { k.resume(returning: nil) } }
        }
    }

    private var enrolled: Bool { ProcessInfo.processInfo.environment["PROBE_ENROLLED"] != "0" }

    /// One phase: tell the host script, give it a second, run the read, record the outcome, let late events drain.
    private func phase(_ name: String, seconds: Double = 20, _ read: @escaping @Sendable () async -> String) async -> String {
        log("WAIT \(name)")
        try? await Task.sleep(nanoseconds: 1_000_000_000)
        let t = Date()
        let r = await race(seconds, read) ?? "PENDING-\(Int(seconds))s"
        log("RESULT \(name) \(r) after \(Int(Date().timeIntervalSince(t)))s")
        try? await Task.sleep(nanoseconds: 6_000_000_000)
        return r
    }

    func testProbe() async throws {
        let ks = self.ks
        var e: NSError?
        log("INFO enrolled-expected=\(enrolled) canEvaluateBiometrics=\(LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &e)) err=\(e?.code ?? 0) canEvalDeviceOwner=\(LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil))")
        // 1. Bare LAContext, no event sent: does the simulator match by itself?
        let bare = await phase("bare-no-event", seconds: 15) { () -> String in
            do { try await LAContext().evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: "probe"); return "MATCHED" }
            catch { return "ERR \((error as? LAError)?.code.rawValue ?? -1)" }
        }
        // 2. Bio slot (biometryCurrentSet): the app's own enable and read.
        var added = true
        do { try ks.enableFaceID { _ in Data("blob".utf8) } } catch { added = false }
        log("INFO enableFaceID added=\(added)")
        let bioRead: @Sendable () async -> String = {
            do { let d = try await ks.faceIdSecret(reason: "probe"); return "SECRET-RETURNED(\(d.count))" }
            catch { return "THROWN \(error)" }
        }
        let b1 = await phase("bio-no-event", bioRead)
        let b2 = await phase("bio-nomatch", bioRead)
        let b3 = await phase("bio-match", bioRead)
        // 3. Linked slot (userPresence + deviceOwnerAuthentication): a typed-password account uses it after sync.
        var ladded = true
        do { try ks.linkedEnable { _ in Data("blob".utf8) } } catch { ladded = false }
        log("INFO linkedEnable added=\(ladded)")
        let linkedRead: @Sendable () async -> String = {
            switch await ks.linkedSecret(reason: "probe") {
            case .secret(let d): return "SECRET-RETURNED(\(d.count))"
            case .cancelled: return "cancelled"; case .failed: return "failed"; case .gone: return "gone"
            }
        }
        let l1 = await phase("linked-no-event", linkedRead)
        let l2 = await phase("linked-nomatch", linkedRead)
        let l3 = await phase("linked-match", linkedRead)
        log("DONE")
        if enrolled { XCTAssertEqual(bare, "PENDING-15s", "the simulator must not match without an event") }
        XCTAssertFalse(b1.hasPrefix("SECRET"), "bio slot opened with no Face ID event: \(b1)")
        XCTAssertFalse(b2.hasPrefix("SECRET"), "bio slot opened on a non-matching face: \(b2)")
        XCTAssertFalse(l1.hasPrefix("SECRET"), "linked slot opened with no Face ID event: \(l1)")
        XCTAssertFalse(l2.hasPrefix("SECRET"), "linked slot opened on a non-matching face: \(l2)")
        if enrolled {
            XCTAssertTrue(b3.hasPrefix("SECRET"), "bio slot did not open on a match: \(b3)")
            XCTAssertTrue(l3.hasPrefix("SECRET"), "linked slot did not open on a match: \(l3)")
        }
    }
}
