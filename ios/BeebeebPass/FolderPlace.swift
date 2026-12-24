import Foundation

#if DEBUG
/// A plain folder as the "iCloud", for tests and `BB_BACKUP_DIR`. Not in Release.
///
/// `BB_BACKUP_FAIL`: `signedout`, `full`, `offline` or `slow`. As in iCloud, a file put while full or offline is in the folder but
/// not uploaded, and it uploads once the trouble is over. `.pending/<name>` marks such a file; the files in `.versions/<name>/` stand
/// for the other versions iCloud keeps of one file.
struct FolderPlace: BackupPlace {
    enum Fail: String, Sendable { case signedOut = "signedout", full, offline, slow }

    let root: URL
    var fail: Fail? = nil
    /// How long an upload or a download takes when slow.
    var slowSeconds = 10.0

    static func fromEnvironment(_ env: [String: String] = ProcessInfo.processInfo.environment) -> FolderPlace? {
        guard let dir = env["BB_BACKUP_DIR"], !dir.isEmpty else { return nil }
        return FolderPlace(root: URL(fileURLWithPath: dir, isDirectory: true), fail: env["BB_BACKUP_FAIL"].flatMap { Fail(rawValue: $0.lowercased()) })
    }

    func problem() async -> BackupProblem? {
        switch fail {
        case .signedOut: return .signedOut
        case .full: return .full
        case .offline: return .offline
        case .slow, nil: return nil
        }
    }

    func list() async throws -> [BackupFile] {
        if fail == .signedOut { throw BackupProblem.signedOut }
        return try await BackupFolder.blocking {
            BackupFolder.files(root, bytes: try BackupFolder.contents(root)) { url in
                let dir = root.appendingPathComponent(".versions/" + url.lastPathComponent, isDirectory: true)
                return (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: [.fileSizeKey])) ?? []
            }
        }
    }

    func put(_ temp: URL, name: String) async throws {
        if fail == .signedOut { throw BackupProblem.signedOut }
        try await BackupFolder.put(temp, into: root, name: name)
        guard fail != nil else { return }
        let mark = pending(name)
        try FileManager.default.createDirectory(at: mark.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data().write(to: mark)
    }

    func state(name: String) async -> CloudState {
        if fail == .signedOut { return .failed(.signedOut) }
        let url = root.appendingPathComponent(name)
        guard FileManager.default.fileExists(atPath: url.path) else { return .failed(.other) }
        let mark = pending(name)
        guard let since = (try? FileManager.default.attributesOfItem(atPath: mark.path))?[.modificationDate] as? Date else { return .uploaded }
        switch fail {
        case .full: return .failed(.full)
        case .offline: return .failed(.offline)
        case .slow:
            let part = Date().timeIntervalSince(since) / slowSeconds
            if part < 1 {
                let total = BackupFolder.size(url)
                return .uploading(sent: Int64(Double(total) * max(part, 0)), total: total)
            }
        case .signedOut, nil: break
        }
        try? FileManager.default.removeItem(at: mark)
        return .uploaded
    }

    func fetch(_ file: BackupFile, progress: @escaping @Sendable (Double) -> Void) async throws -> URL {
        if fail == .signedOut { throw BackupProblem.signedOut }
        if fail == .offline { throw BackupProblem.offline }
        if fail == .slow {
            for step in 0..<20 {
                progress(Double(step) / 20)
                try await Task.sleep(for: .seconds(slowSeconds / 20))
            }
        }
        let copy = try await BackupFolder.copyOut(file.url, name: file.name)
        progress(1)
        return copy
    }

    func remove(names: [String]) async throws {
        if fail == .signedOut { throw BackupProblem.signedOut }
        if fail == .offline { throw BackupProblem.offline }
        var failure: Error?
        for name in names {
            do {
                try await BackupFolder.remove(name, from: root)
                try? FileManager.default.removeItem(at: pending(name))
                try? FileManager.default.removeItem(at: root.appendingPathComponent(".versions/" + name))
            } catch { failure = failure ?? error }
        }
        if let failure { throw failure }
    }

    private func pending(_ name: String) -> URL { root.appendingPathComponent(".pending/" + name) }
}
#endif
