import Foundation

/// App-group file store for the offline vault (`LocalStorage` of the uniffi crate). Files live under
/// `<group container>/local/`. The container is part of encrypted device backups on purpose: the files are
/// ciphertext and the password or the recovery phrase restores them. Names are flat paths of
/// `[A-Za-z0-9._/-]`; `..` is refused.
final class GroupStorage: LocalStorage {
    /// The app group of this build variant, from the Info.plist key `BBAppGroup` (ios/project.yml, PASS_VARIANT).
    /// The app and the AutoFill extension carry the same value.
    static let groupId = (Bundle.main.object(forInfoDictionaryKey: "BBAppGroup") as? String) ?? "group.io.beebeeb.pass"
    static let shared = GroupStorage()

    /// Called after a write or a remove. The app's backup sets it; nil in the AutoFill extension.
    static var didChange: (@Sendable () -> Void)?

    private let root: URL?
    private let fm = FileManager.default

    /// `root` is for tests and the self-check; production uses `shared`.
    init(root: URL? = nil) {
        self.root = root ?? FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: Self.groupId)?
            .appendingPathComponent("local", isDirectory: true)
    }

    private func fail(_ m: String) -> PassFfiError { PassFfiError.Failed(message: m) }

    private func dir() throws -> URL {
        guard let root else { throw fail("app group container unavailable") }
        if !fm.fileExists(atPath: root.path) {
            try fm.createDirectory(at: root, withIntermediateDirectories: true,
                                   attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        }
        return root
    }

    private static let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._/-")

    private func check(_ name: String) throws {
        let ok = !name.isEmpty
            && name.unicodeScalars.allSatisfy { Self.allowed.contains($0) }
            && !name.contains("..")
            && !name.hasPrefix("/") && !name.hasSuffix("/") && !name.contains("//")
        guard ok else { throw fail("invalid storage name") }
    }

    private func url(_ name: String) throws -> URL {
        try check(name)
        return try dir().appendingPathComponent(name)
    }

    /// Makes no folder: on a full iPhone that fails, and a vault that is not there reads as absent, not as an error.
    func read(name: String) throws -> Data? {
        try check(name)
        guard let u = root?.appendingPathComponent(name) else { return nil }
        guard fm.fileExists(atPath: u.path) else { return nil }
        return try Data(contentsOf: u)
    }

    func write(name: String, bytes: Data) throws {
        let u = try url(name)
        let parent = u.deletingLastPathComponent()
        if !fm.fileExists(atPath: parent.path) {
            try fm.createDirectory(at: parent, withIntermediateDirectories: true,
                                   attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        }
        try bytes.write(to: u, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        Self.didChange?()
    }

    func remove(name: String) throws {
        let u = try url(name)
        if fm.fileExists(atPath: u.path) { try fm.removeItem(at: u) }
        Self.didChange?()
    }

    func list(prefix: String) throws -> [String] {
        let base = try dir()
        guard let en = fm.enumerator(at: base, includingPropertiesForKeys: [.isRegularFileKey]) else { return [] }
        let basePath = base.resolvingSymlinksInPath().path + "/"
        var out: [String] = []
        for case let f as URL in en {
            guard (try? f.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true else { continue }
            let p = f.resolvingSymlinksInPath().path
            guard p.hasPrefix(basePath) else { continue }
            let rel = String(p.dropFirst(basePath.count))
            if rel.hasPrefix(prefix) { out.append(rel) }
        }
        return out.sorted()
    }

    /// The app and the AutoFill extension open the same files: core takes turns through a lock file beside this folder.
    func folder() -> String? { root?.path }

    #if DEBUG
    /// Self-check on a scratch directory inside the group container (or `dir` when given): write, read, list
    /// 3 names, refuse `../x`. Returns one line per step; the last line starts with `PASS` or `FAIL`.
    static func selfCheck(dir: URL? = nil) -> [String] {
        var log: [String] = []
        var ok = true
        func step(_ n: String, _ pass: Bool, _ extra: String = "") { log.append("\(pass ? "ok  " : "FAIL") \(n) \(extra)"); if !pass { ok = false } }
        let scratch = dir ?? FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: groupId)?
            .appendingPathComponent("local-selfcheck", isDirectory: true)
        guard let scratch else { return ["FAIL app group container unavailable"] }
        try? FileManager.default.removeItem(at: scratch)
        let s = GroupStorage(root: scratch)
        do {
            let a = Data("alpha".utf8)
            try s.write(name: "vault.bin", bytes: a)
            step("write+read", try s.read(name: "vault.bin") == a)
            try s.write(name: "att/one", bytes: Data([1]))
            try s.write(name: "att/two", bytes: Data([2]))
            let l = try s.list(prefix: "")
            step("list 3 names", l == ["att/one", "att/two", "vault.bin"], "\(l)")
            let la = try s.list(prefix: "att/")
            step("list prefix att/", la == ["att/one", "att/two"], "\(la)")
            try s.remove(name: "att/one"); try s.remove(name: "att/one")
            step("remove (twice ok)", try s.read(name: "att/one") == nil)
            step("read absent is nil", try s.read(name: "nope") == nil)
            var refused = 0
            for bad in ["../x", "a/../b", "/abs", "sp ace", ""] {
                do { try s.write(name: bad, bytes: a) } catch { refused += 1 }
            }
            step("refuse ../x and bad names", refused == 5, "refused \(refused)/5")
            step("nothing escaped", !FileManager.default.fileExists(atPath: scratch.deletingLastPathComponent().appendingPathComponent("x").path))
        } catch { step("no throw", false, "\(error)") }
        try? FileManager.default.removeItem(at: scratch)
        log.append(ok ? "PASS GroupStorage self-check" : "FAIL GroupStorage self-check")
        return log
    }

    /// DEBUG: makes a throwaway vault in a scratch dir, then checks `localMasterKeyMatches` with its own words (true) and
    /// with the same words rotated (false). Logs only true/false, never a word.
    static func masterKeySelfCheck() -> String {
        guard let dir = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: groupId)?
            .appendingPathComponent("local-mk-selfcheck", isDirectory: true) else { return "FAIL no container" }
        try? FileManager.default.removeItem(at: dir)
        defer { try? FileManager.default.removeItem(at: dir) }
        do {
            let st = GroupStorage(root: dir)
            let c = try LocalCreate.begin()
            let words = try c.words()
            let parts = words.split(separator: " ").map(String.init)
            try c.confirmWords(answers: try c.challengePositions().map { parts[Int($0) - 1] })
            _ = try c.finish(storage: st, fetch: URLSessionFetch(base: "http://localhost:1"), password: "selfcheck-pw-1234", nowMs: 0)
            let right = try localMasterKeyMatches(words, storage: st)
            let wrong = try localMasterKeyMatches((Array(parts.dropFirst()) + [parts[0]]).joined(separator: " "), storage: st)
            return "\(right && !wrong ? "PASS" : "FAIL") right=\(right) wrong=\(wrong)"
        } catch { return "FAIL \(error)" }
    }

    /// DEBUG: a throwaway local vault in the real store (password "debug-pw-1234"); the words are never shown.
    static func seedDebugVault() {
        _ = try? PassSession.localCreate(storage: shared, fetch: URLSessionFetch(base: "http://localhost:1"), password: "debug-pw-1234", nowMs: 0)
    }
    #endif
}

/// Verify-only check of the 12 words against the local vault file (core `local_check_master_key`): no password, no write.
/// `false` is the core's `wrong_words`; any other failure is thrown.
func localMasterKeyMatches(_ words: String, storage: LocalStorage = GroupStorage.shared) throws -> Bool {
    do { try localCheckMasterKey(storage: storage, words: words); return true }
    catch PassFfiError.Failed(let m) where m.contains("wrong_words") || m.contains("wrong_phrase") { return false }
}

/// pass-ios-launch 102: which login the last password fill used, so a one-time-code request for the same site within
/// 3 minutes offers that login first. {item id, vault id, host, time} only: no secret, no code. In the app group's
/// UserDefaults under one key; cleared when it expires, on lock and on sign-out.
struct LastFill: Codable, Equatable {
    static let key = "lastfill.v1"
    static let ttl: TimeInterval = 180
    /// pass-ios-launch 105: the identities raised for the last fill (see `RankBoost`), so they can be lowered again.
    static let rankKey = "lastfill.rank.v1"
    let itemId: String, vaultId: String, host: String, at: TimeInterval

    private static func defaults() -> UserDefaults? { UserDefaults(suiteName: GroupStorage.groupId) }

    static func record(itemId: String, vaultId: String, host: String, now: Date = .now, in d: UserDefaults? = defaults()) {
        guard !host.isEmpty, let d,
              let data = try? JSONEncoder().encode(LastFill(itemId: itemId, vaultId: vaultId, host: host.lowercased(),
                                                            at: now.timeIntervalSince1970)) else { return }
        d.set(data, forKey: key)
    }

    /// The record while it is under 3 minutes old and the asking page is the same site (an empty `host`, a plain text
    /// field, matches any). An expired record is removed.
    static func current(host: String, now: Date = .now, in d: UserDefaults? = defaults()) -> LastFill? {
        guard let d, let data = d.data(forKey: key), let r = try? JSONDecoder().decode(LastFill.self, from: data) else { return nil }
        let age = now.timeIntervalSince1970 - r.at
        guard age >= 0, age < ttl else { d.removeObject(forKey: key); return nil }
        let h = host.lowercased()
        guard h.isEmpty || h == r.host || h.hasSuffix("." + r.host) || r.host.hasSuffix("." + h) else { return nil }
        return r
    }

    static func clear(in d: UserDefaults? = defaults()) { d?.removeObject(forKey: key) }
}
