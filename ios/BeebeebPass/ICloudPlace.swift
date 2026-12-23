import Foundation
import Network
import os

/// A place throws the problem itself when it knows it (signed out, offline), a `BackupError` otherwise.
extension BackupProblem: Error {}

enum BackupPlaces {
    static var current: any BackupPlace {
        #if DEBUG
        if let folder = FolderPlace.fromEnvironment() { return folder }
        #endif
        return ICloudPlace()
    }

    /// Posted on the main thread when iCloud reports a change after its first answer. On a fresh install that first answer
    /// is often empty and the files follow, so whoever shows a list asks again on this.
    static let changed = Notification.Name("io.beebeeb.pass.backup-place-changed")
}

/// The person's own iCloud Drive, folder "Pass" (the container `BBICloudContainer`, Documents).
struct ICloudPlace: BackupPlace {
    /// How long a list waits for iCloud's first answer. The watch goes on after it.
    static let firstAnswerSeconds = 20.0

    func problem() async -> BackupProblem? {
        guard let documents = await ICloudContainer.documents() else { return .signedOut }
        guard await Self.online() else { return .offline }
        return await ICloudWatch.shared.quotaFull(documents) ? .full : nil
    }

    func list() async throws -> [BackupFile] {
        guard let documents = await ICloudContainer.documents() else { throw BackupProblem.signedOut }
        guard let seen = await ICloudWatch.shared.items(documents, wait: Self.firstAnswerSeconds) else { throw BackupError.ioFailed }
        let gone = await ICloudWatch.shared.removed
        return try await BackupFolder.blocking {
            // The folder on disk adds a file that was put a moment ago and that the query does not have yet.
            var bytes = try BackupFolder.contents(documents).filter { !gone.contains($0.key) }
            for (name, facts) in seen { bytes[name] = facts.bytes }
            return BackupFolder.files(documents, bytes: bytes) { url in
                // Read only: a conflict is never marked resolved and no version is ever removed.
                (NSFileVersion.unresolvedConflictVersionsOfItem(at: url) ?? []).map(\.url)
            }
        }
    }

    func put(_ temp: URL, name: String) async throws {
        guard let documents = await ICloudContainer.documents() else { throw BackupProblem.signedOut }
        if await ICloudWatch.shared.facts(name) != nil { throw BackupError.alreadyExists }
        try await BackupFolder.put(temp, into: documents, name: name)
        await ICloudWatch.shared.added(name)
    }

    /// `remote` also means iCloud has it: iOS dropped the local copy of an uploaded file.
    func state(name: String) async -> CloudState {
        guard let documents = await ICloudContainer.documents() else { return .failed(.signedOut) }
        await ICloudWatch.shared.start(documents)
        let online = await Self.online()
        if let facts = await ICloudWatch.shared.facts(name) { return facts.state(online: online) }
        guard let facts = try? await BackupFolder.blocking({ CloudFacts(url: documents.appendingPathComponent(name)) }) else {
            return .failed(.other)
        }
        return facts.state(online: online)
    }

    func fetch(_ file: BackupFile, progress: @escaping @Sendable (Double) -> Void) async throws -> URL {
        guard let documents = await ICloudContainer.documents() else { throw BackupProblem.signedOut }
        await ICloudWatch.shared.start(documents)
        let main = documents.appendingPathComponent(file.name)
        // Another version of the file has its own URL; the coordinated read below downloads that one.
        if BackupFolder.same(main, file.url) { try await download(main, name: file.name, progress: progress) }
        let copy = try await BackupFolder.copyOut(file.url, name: file.name)
        progress(1)
        return copy
    }

    /// Offline iOS would only note the delete for later, so nothing is touched and the files stay listed.
    func remove(names: [String]) async throws {
        guard let documents = await ICloudContainer.documents() else { throw BackupProblem.signedOut }
        guard await Self.online() else { throw BackupProblem.offline }
        var failure: Error?
        for name in names {
            do {
                try await BackupFolder.remove(name, from: documents)
                await ICloudWatch.shared.dropped(name)
            } catch { failure = failure ?? error }
        }
        if let failure { throw failure }
    }

    private func download(_ url: URL, name: String, progress: @Sendable (Double) -> Void) async throws {
        try await BackupFolder.blocking {
            guard CloudFacts(url: url)?.here != true else { return }
            try FileManager.default.startDownloadingUbiquitousItem(at: url)
        }
        var offlineSince: Date?
        while true {
            try Task.checkCancellation()
            // From the disk, not from the watch, which may be a moment behind.
            if let facts = try await BackupFolder.blocking({ CloudFacts(url: url) }) {
                if facts.here { return }
                if let error = facts.downloadError { throw CloudFacts.problem(error, online: await Self.online()) }
            }
            if let percent = await ICloudWatch.shared.facts(name)?.downloadPercent { progress(min(percent / 100, 0.99)) }
            if await Self.online() {
                offlineSince = nil
            } else {
                let since = offlineSince ?? Date()
                offlineSince = since
                if Date().timeIntervalSince(since) > 10 { throw BackupProblem.offline }
            }
            try await Task.sleep(for: .milliseconds(500))
        }
    }

    /// Whether there is a network path now.
    static func online() async -> Bool {
        let monitor = NWPathMonitor()
        return await withCheckedContinuation { done in
            let answered = OSAllocatedUnfairLock(initialState: false)
            monitor.pathUpdateHandler = { path in
                let again = answered.withLock { was in defer { was = true }; return was }
                guard !again else { return }
                monitor.cancel()
                done.resume(returning: path.status == .satisfied)
            }
            monitor.start(queue: DispatchQueue(label: "io.beebeeb.pass.backup-path"))
        }
    }
}

/// What iOS says about one file in iCloud.
struct CloudFacts: Sendable {
    var bytes: Int64 = 0
    var uploaded = false
    var uploading = false
    var uploadPercent = 0.0
    var uploadError: NSError?
    /// The content is on this iPhone.
    var here = true
    var downloading = false
    var downloadPercent: Double?
    var downloadError: NSError?

    func state(online: Bool) -> CloudState {
        if !here {
            if let downloadError { return .failed(Self.problem(downloadError, online: online)) }
            return downloading ? .downloading((downloadPercent ?? 0) / 100) : .remote
        }
        if uploaded { return .uploaded }
        if let uploadError { return .failed(Self.problem(uploadError, online: online)) }
        if !online { return .failed(.offline) }
        if uploading { return .uploading(sent: Int64(Double(bytes) * min(max(uploadPercent, 0), 100) / 100), total: bytes) }
        return .local
    }

    /// Full only for iCloud's own quota error (a full iPhone is not a full iCloud); offline only without a network path.
    static func problem(_ error: Error, online: Bool) -> BackupProblem {
        if isQuota(error) { return .full }
        return online ? .other : .offline
    }

    static func isQuota(_ error: Error) -> Bool {
        var next: NSError? = error as NSError
        for _ in 0..<8 {
            guard let e = next else { return false }
            switch (e.domain, e.code) {
            case (NSCocoaErrorDomain, NSUbiquitousFileNotUploadedDueToQuotaError),
                 ("NSFileProviderErrorDomain", -1003), // insufficientQuota
                 ("CKErrorDomain", 25): // quotaExceeded
                return true
            default: next = e.userInfo[NSUnderlyingErrorKey] as? NSError
            }
        }
        return false
    }
}

extension CloudFacts {
    /// Straight from the file system; nil when there is no such file. Not on the main thread.
    init?(url: URL) {
        var url = url
        url.removeAllCachedResourceValues()
        guard let v = try? url.resourceValues(forKeys: [
            .fileSizeKey, .ubiquitousItemIsUploadedKey, .ubiquitousItemIsUploadingKey, .ubiquitousItemUploadingErrorKey,
            .ubiquitousItemDownloadingStatusKey, .ubiquitousItemIsDownloadingKey, .ubiquitousItemDownloadingErrorKey,
        ]) else { return nil }
        bytes = Int64(v.fileSize ?? 0)
        uploaded = v.ubiquitousItemIsUploaded ?? false
        uploading = v.ubiquitousItemIsUploading ?? false
        uploadError = v.ubiquitousItemUploadingError
        here = v.ubiquitousItemDownloadingStatus != .notDownloaded
        downloading = v.ubiquitousItemIsDownloading ?? false
        downloadError = v.ubiquitousItemDownloadingError
    }

    init(item: NSMetadataItem) {
        func value<T>(_ key: String) -> T? { item.value(forAttribute: key) as? T }
        bytes = (value(NSMetadataItemFSSizeKey) as NSNumber?)?.int64Value ?? 0
        uploaded = value(NSMetadataUbiquitousItemIsUploadedKey) ?? false
        uploading = value(NSMetadataUbiquitousItemIsUploadingKey) ?? false
        uploadPercent = value(NSMetadataUbiquitousItemPercentUploadedKey) ?? 0
        uploadError = value(NSMetadataUbiquitousItemUploadingErrorKey)
        here = value(NSMetadataUbiquitousItemDownloadingStatusKey) != NSMetadataUbiquitousItemDownloadingStatusNotDownloaded
        downloading = value(NSMetadataUbiquitousItemIsDownloadingKey) ?? false
        downloadPercent = value(NSMetadataUbiquitousItemPercentDownloadedKey)
        downloadError = value(NSMetadataUbiquitousItemDownloadingErrorKey)
    }
}

/// Finds the container. The lookup can block for long, so it never runs on the main thread.
private enum ICloudContainer {
    private static let lock = NSLock()
    private static var known: (token: NSObject, documents: URL)?

    /// Nil when signed out; iCloud Drive switched off for Pass looks the same to an app.
    static func documents() async -> URL? {
        try? await BackupFolder.blocking { try lookUp() }
    }

    private static func lookUp() throws -> URL {
        guard let token = FileManager.default.ubiquityIdentityToken as? NSObject,
              let id = Bundle.main.object(forInfoDictionaryKey: "BBICloudContainer") as? String, !id.isEmpty else { throw BackupProblem.signedOut }
        // Kept for this Apple account only.
        if let hit = lock.withLock({ known }), hit.token.isEqual(token) { return hit.documents }
        guard let root = FileManager.default.url(forUbiquityContainerIdentifier: id) else { throw BackupProblem.signedOut }
        let documents = root.appendingPathComponent("Documents", isDirectory: true)
        lock.withLock { known = (token, documents) }
        return documents
    }
}

/// One metadata query for the life of the app: the list, and how far each file is.
@MainActor
private final class ICloudWatch {
    static let shared = ICloudWatch()

    private var query: NSMetadataQuery?
    private var documents: URL?
    /// Nil until iCloud's first answer.
    private var seen: [String: CloudFacts]?
    /// Deleted here, while the query still lists them.
    private(set) var removed: Set<String> = []
    private var waiting: [UUID: CheckedContinuation<Void, Never>] = [:]

    private init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.NSMetadataQueryDidFinishGathering, .NSMetadataQueryDidUpdate] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                MainActor.assumeIsolated {
                    guard let self, let query = self.query, note.object as? NSMetadataQuery === query else { return }
                    self.read(query)
                }
            }
        }
        // Signed out, or another Apple account: what was seen is not this account's.
        center.addObserver(forName: .NSUbiquityIdentityDidChange, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.stop()
                NotificationCenter.default.post(name: BackupPlaces.changed, object: nil)
            }
        }
    }

    func start(_ documents: URL) {
        if query != nil, self.documents == documents { return }
        stop()
        self.documents = documents
        let query = NSMetadataQuery()
        query.searchScopes = [NSMetadataQueryUbiquitousDocumentsScope]
        query.predicate = NSPredicate(format: "%K LIKE %@", NSMetadataItemFSNameKey, "*." + BackupFolder.ext)
        self.query = query
        if !query.start() { stop() }
    }

    /// Nil when iCloud gave no answer in time.
    func items(_ documents: URL, wait seconds: Double) async -> [String: CloudFacts]? {
        start(documents)
        if seen == nil {
            let id = UUID()
            await withCheckedContinuation { done in
                waiting[id] = done
                Task {
                    try? await Task.sleep(for: .seconds(seconds))
                    self.waiting.removeValue(forKey: id)?.resume()
                }
            }
        }
        return seen
    }

    func facts(_ name: String) -> CloudFacts? { seen?[name] }

    func quotaFull(_ documents: URL) -> Bool {
        start(documents)
        return seen?.values.contains { !$0.uploaded && $0.uploadError.map(CloudFacts.isQuota) == true } ?? false
    }

    func added(_ name: String) { removed.remove(name) }

    func dropped(_ name: String) {
        guard seen?.removeValue(forKey: name) != nil else { return }
        removed.insert(name)
    }

    private func stop() {
        query?.stop()
        query = nil
        documents = nil
        seen = nil
        removed = []
    }

    private func read(_ query: NSMetadataQuery) {
        query.disableUpdates()
        defer { query.enableUpdates() }
        var now: [String: CloudFacts] = [:]
        for case let item as NSMetadataItem in query.results {
            // Straight in the folder only: every other call works by name there.
            guard let url = item.value(forAttribute: NSMetadataItemURLKey) as? URL, let documents,
                  BackupFolder.same(url.deletingLastPathComponent(), documents) else { continue }
            now[url.lastPathComponent] = CloudFacts(item: item)
        }
        removed.formIntersection(now.keys)
        for name in removed { now[name] = nil }
        let first = seen == nil
        seen = now
        for done in waiting.values { done.resume() }
        waiting = [:]
        if !first { NotificationCenter.default.post(name: BackupPlaces.changed, object: nil) }
    }
}

/// File work both places share. Every read, write and delete goes through `NSFileCoordinator`, off the main thread.
enum BackupFolder {
    static let ext = "bbpass-backup"

    /// Off the main thread. What the system throws comes out as one of our own errors.
    static func blocking<T>(_ work: @escaping () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(with: Result { try work() }.mapError { error in
                    if error is BackupError || error is BackupProblem { return error }
                    if (error as? CocoaError)?.code == .userCancelled { return CancellationError() }
                    return CloudFacts.isQuota(error) ? BackupProblem.full : BackupError.ioFailed
                })
            }
        }
    }

    static func same(_ a: URL, _ b: URL) -> Bool { a.standardizedFileURL.path == b.standardizedFileURL.path }

    /// Name and size of what is in the folder; empty when the folder is not there yet.
    static func contents(_ folder: URL) throws -> [String: Int64] {
        let urls: [URL]
        do {
            urls = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.fileSizeKey], options: .skipsHiddenFiles)
        } catch CocoaError.fileReadNoSuchFile { return [:] }
        return Dictionary(urls.map { ($0.lastPathComponent, size($0)) }, uniquingKeysWith: { a, _ in a })
    }

    /// Our backups, newest first. Each version `versions` gives for a file is a file of its own: same name, its own URL.
    static func files(_ folder: URL, bytes: [String: Int64], versions: (URL) -> [URL]) -> [BackupFile] {
        var out: [BackupFile] = []
        for (name, size) in bytes {
            guard let (ms, lineage) = parse(name) else { continue }
            let url = folder.appendingPathComponent(name)
            out.append(BackupFile(name: name, url: url, ms: ms, bytes: size, lineage: lineage))
            out += versions(url).map { BackupFile(name: name, url: $0, ms: ms, bytes: Self.size($0), lineage: lineage) }
        }
        return out.sorted { ($0.ms, $0.name, $0.url.path) > ($1.ms, $1.name, $1.url.path) }
    }

    /// Also the name iCloud Drive gives the second of two files that were made with one name: "… 2.bbpass-backup".
    private static func parse(_ name: String) -> (ms: Int64, lineage: String)? {
        if let ours = BackupPolicy.parse(name) { return ours }
        guard let tail = name.range(of: #" \(?\d+\)?\."# + ext + "$", options: .regularExpression) else { return nil }
        return BackupPolicy.parse(name[..<tail.lowerBound] + "." + ext)
    }

    static func put(_ temp: URL, into folder: URL, name: String) async throws {
        try check(name)
        try await blocking {
            let fm = FileManager.default
            try fm.createDirectory(at: folder, withIntermediateDirectories: true)
            // iOS uploads it while the iPhone is locked, so it may not be sealed then. It is ciphertext.
            try fm.setAttributes([.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: temp.path)
            let coordinator = NSFileCoordinator()
            do {
                try coordinate({ coordinator.coordinate(writingItemAt: folder.appendingPathComponent(name), options: [], error: $0, byAccessor: $1) }) {
                    try fm.moveItem(at: temp, to: $0) // refuses an existing name
                }
            } catch CocoaError.fileWriteFileExists { throw BackupError.alreadyExists }
        }
    }

    /// A copy in a private temp folder of its own; the caller deletes it.
    static func copyOut(_ url: URL, name: String) async throws -> URL {
        try check(name)
        let coordinator = NSFileCoordinator()
        return try await withTaskCancellationHandler {
            try await blocking {
                let fm = FileManager.default
                let dir = fm.temporaryDirectory.appendingPathComponent("backup-open-" + UUID().uuidString, isDirectory: true)
                try fm.createDirectory(at: dir, withIntermediateDirectories: true)
                let copy = dir.appendingPathComponent(name)
                do {
                    try coordinate({ coordinator.coordinate(readingItemAt: url, options: .withoutChanges, error: $0, byAccessor: $1) }) {
                        try fm.copyItem(at: $0, to: copy)
                    }
                } catch {
                    try? fm.removeItem(at: dir)
                    throw error
                }
                return copy
            }
        } onCancel: { coordinator.cancel() }
    }

    /// Deletes the file with every version iCloud keeps of it. A file that is already gone is fine.
    static func remove(_ name: String, from folder: URL) async throws {
        try check(name)
        try await blocking {
            let coordinator = NSFileCoordinator()
            do {
                try coordinate({ coordinator.coordinate(writingItemAt: folder.appendingPathComponent(name), options: .forDeleting, error: $0, byAccessor: $1) }) {
                    try FileManager.default.removeItem(at: $0)
                }
            } catch CocoaError.fileNoSuchFile {}
        }
    }

    /// A name can only mean one of our files in the folder itself.
    private static func check(_ name: String) throws {
        guard !name.contains("/"), !name.hasPrefix("."), name.hasSuffix("." + ext) else { throw BackupError.ioFailed }
    }

    static func size(_ url: URL) -> Int64 { Int64((try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }

    private static func coordinate(_ call: (NSErrorPointer, (URL) -> Void) -> Void, _ work: @escaping (URL) throws -> Void) throws {
        var refused: NSError?
        var result: Result<Void, Error>?
        call(&refused) { url in result = Result { try work(url) } }
        if let refused { throw refused }
        guard let result else { throw BackupError.ioFailed }
        try result.get()
    }
}
