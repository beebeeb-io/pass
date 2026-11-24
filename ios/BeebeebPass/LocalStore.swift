import Foundation

/// App-group file store for the offline vault (`LocalStorage` of the uniffi crate). Files live under
/// `<group container>/local/`. The container is part of encrypted device backups on purpose: the files are
/// ciphertext and the password or the recovery phrase restores them. Names are flat paths of
/// `[A-Za-z0-9._/-]`; `..` is refused.
final class GroupStorage: LocalStorage {
    static let groupId = "group.io.beebeeb.pass"
    static let shared = GroupStorage()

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

    private func url(_ name: String) throws -> URL {
        let ok = !name.isEmpty
            && name.unicodeScalars.allSatisfy { Self.allowed.contains($0) }
            && !name.contains("..")
            && !name.hasPrefix("/") && !name.hasSuffix("/") && !name.contains("//")
        guard ok else { throw fail("invalid storage name") }
        return try dir().appendingPathComponent(name)
    }

    func read(name: String) throws -> Data? {
        let u = try url(name)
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
    }

    func remove(name: String) throws {
        let u = try url(name)
        if fm.fileExists(atPath: u.path) { try fm.removeItem(at: u) }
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
    #endif
}
