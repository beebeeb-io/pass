import BackgroundTasks
import Combine
import Network
import SwiftUI
import UIKit

/// Decides when the offline vault is backed up, does it and reports. Offline vaults only, and only after a yes.
///
/// One run at a time: compare the vault on disk with the ledger, write a words-only file, hand it to the place, wait until
/// it is uploaded, and only then let older files go. It needs no open vault, so it also works in the background while Pass
/// is locked, and it finds what AutoFill saved while the app was closed.
@MainActor
final class BackupEngine: ObservableObject {
    static let shared = BackupEngine()

    @Published private(set) var status: BackupStatus = .off(copyKept: nil)
    /// The one answer to "is my vault in iCloud?" for every screen.
    @Published private(set) var inCloud: BackupInCloud = .nothing
    /// The vault is removed and its backup could not be deleted; the app root says so.
    @Published var deleteFailed = false
    /// An open offline vault was never asked "Back up to iCloud?".
    @Published private(set) var needsAsk = false
    /// Backups seen in the place, newest first, for Welcome. info comes later, once the file was read here.
    @Published private(set) var found: [BackupFile] = []

    /// What the engine works with; tests give their own.
    struct Env {
        var storage: LocalStorage = GroupStorage.shared
        var place: () -> any BackupPlace = { BackupPlaces.current }
        var ledgerFolder: URL? = BackupLedger.defaultDirectory
        var temp = FileManager.default.temporaryDirectory.appendingPathComponent("backup-outgoing", isDirectory: true)
        var nowMs: () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000) }
        var sleep: (_ seconds: Double) async -> Void = { try? await Task.sleep(for: .seconds($0)) }
        /// The Apple account in iCloud; nil when signed out.
        var identity: () -> NSObject? = { FileManager.default.ubiquityIdentityToken as? NSObject }
        var device = BackupDevice.model
    }

    private let env: Env
    private weak var app: AppModel?

    /// The ledger of the vault that is here, or of the one that just went (its copies can still be deleted).
    private var ledger: BackupLedger?
    private(set) var vaultHere = false
    private var run: Task<Void, Never>?
    private var again = false
    private var forced = false
    private var progress: (sent: Int64, total: Int64)?
    private var problem: BackupProblem?

    /// The vault's fingerprint when it was last looked at; nil after a change.
    private var seen: String?
    /// Counts changes, so that a fingerprint read during one is not kept.
    private var changes = 0
    /// The vault that core refused as too large: not tried again until it changes.
    private var tooLarge: String?

    private var firstChangeMs: Int64?
    private var lastChangeMs: Int64 = 0
    private var changeTask: Task<Void, Never>?
    /// A large vault changed less than an hour after its last backup.
    private var held = false

    private var askTask: Task<Void, Never>?
    private var watching: Set<AnyCancellable> = []
    private var network: NWPathMonitor?
    private var offline = false
    private var looking = false
    private var peeked: [URL: BackupInfo?] = [:]

    /// Files of the ledger that the last list did not have, and since when. Until they show up or are forgotten they do
    /// not count as in iCloud.
    private var missing: [String: Int64] = [:]
    private var recheck: Task<Void, Never>?
    /// Files the engine deleted itself: a list made just before must not bring them back.
    private var removedHere: Set<String> = []
    private var checking = false
    private var checkAgain = false

    /// How long an upload may stand still before the run stops waiting; the next moment looks again.
    private static let uploadWaitMs: Int64 = 120_000
    /// iCloud's first list, after signing in again for example, can be empty while the files follow. Only a file that is
    /// still missing this much later is taken as deleted.
    private static let missingMs: Int64 = 30_000

    init(_ env: Env = Env()) { self.env = env }

    // MARK: what the screens read

    /// Files of this vault are in the place, or on their way there.
    var hasCopies: Bool { ledger.map { !$0.files.isEmpty } ?? false }
    /// Some backup of this vault once reached iCloud. It may be old: a screen reads `inCloud`.
    var reachedICloud: Bool { ledger?.files.contains(where: \.uploaded) ?? false }

    /// The newest backup is a large one and the vault changed since: the next can be up to an hour away. Never for a small vault,
    /// whose backup follows within minutes. Not looked at yet: only a change that was seen counts.
    var largeChangesWait: Bool {
        guard let newest, newest.bytes > BackupPolicy.largeBytes else { return false }
        return seen.map { $0 != ledger?.fingerprint } ?? (firstChangeMs != nil || held)
    }

    private var isOn: Bool { vaultHere && ledger?.answer == .yes }
    /// The newest file this installation wrote for the current lineage.
    private var newest: BackupLedger.File? {
        guard let ledger else { return nil }
        return ledger.files.filter { $0.lineage == ledger.lineage && $0.verified }.max { $0.ms < $1.ms }
    }

    private func publish() {
        let now: BackupStatus
        if !isOn {
            now = .off(copyKept: copyKept())
        } else {
            let last = ledger?.lastMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
            if let progress { now = .running(sent: progress.sent, total: progress.total) }
            else if let problem { now = .failed(problem, last: last) }
            else { now = .on(last: last, pending: firstChangeMs != nil || held || newest?.uploaded == false) }
        }
        if now != status { status = now }
        let there = standing()
        if there != inCloud { inCloud = there }
    }

    private func standing() -> BackupInCloud {
        guard let ledger, !ledger.files.isEmpty else { return .nothing }
        let uploaded = ledger.files.filter { $0.uploaded && missing[$0.name] == nil }
        // Also the opened backup while nothing has changed since, even when iCloud has a newer one.
        if let seen, let same = uploaded.filter({ $0.fingerprint == seen }).max(by: { $0.ms < $1.ms }) {
            return .current(BackupText.date(ms: same.ms))
        }
        // The vault's own files first: the one it was restored from counts only while there is no other.
        guard let last = uploaded.filter({ $0.lineage == ledger.lineage }).max(by: { $0.ms < $1.ms })
                ?? uploaded.max(by: { $0.ms < $1.ms }) else { return .waiting }
        let date = BackupText.date(ms: last.ms)
        // An older ledger has only the fingerprint of the newest own file.
        guard let seen, last == newest, last.fingerprint == nil, seen == ledger.fingerprint else { return .outdated(date) }
        return .current(date)
    }

    /// Compares the record with iCloud and with the vault as it is now. A screen that says something about the backup calls
    /// it when it opens, also with the backup off. A list that cannot be read changes nothing.
    func check() async {
        load()
        checkIdentity()
        // Without files in the ledger iCloud may still have some that it did not list before.
        guard vaultHere, let l = ledger, hasCopies || l.answer != .unasked || !l.restoredFrom.isEmpty else { return publish() }
        let place = env.place()
        // Not for another vault or another Apple account that came in while iCloud answered.
        if let there = try? await place.list(), ledger?.storeId == l.storeId, ledger?.cloudIdentity == l.cloudIdentity {
            takeBack(there)
            // The names from before the list: a file written in the meantime is not missing.
            noteMissing(l.files.map(\.name), listed: Set(there.map(\.name)))
        }
        await noteUploads(place)
        if isOn { kick() }   // the run sends what is missing
        await measure()
    }

    /// `check` for iCloud's own reports, which can come many at a time: one at a time, and one more after the last.
    private func checkSoon() {
        checkAgain = true
        guard !checking else { return }
        checking = true
        Task {
            while checkAgain {
                checkAgain = false
                await check()
            }
            checking = false
        }
    }

    /// Files of this vault that iCloud lists and the ledger does not have (any more).
    private func takeBack(_ there: [BackupFile]) {
        var back: [BackupLedger.File] = []
        for f in there where !removedHere.contains(f.name) && !(ledger?.files.contains { $0.name == f.name } ?? true) {
            if let old = ledger?.gone?.first(where: { $0.name == f.name }) {
                back.append(old)
            } else if run == nil, f.lineage == ledger?.lineage, BackupPolicy.parse(f.name) != nil {
                // Not during a run: that adds the file it just wrote itself. `noteUploads` finds out whether it is uploaded.
                back.append(.init(name: f.name, ms: f.ms, bytes: f.bytes, lineage: f.lineage, items: nil, uploaded: false, verified: false))
            } else { continue }
            ledger?.files.append(back[back.count - 1])   // at once: a list can have one name twice (F14)
            ledger?.gone?.removeAll { $0.name == f.name }
        }
        guard !back.isEmpty else { return }
        // The ledger's fingerprint belongs to the newest file.
        if let newest, back.contains(newest) { ledger?.fingerprint = newest.fingerprint }
        noteLast()
        save()
    }

    /// Forgets the files that are missing for the second time, and looks again later for those missing for the first time.
    private func noteMissing(_ known: [String], listed: Set<String>) {
        let now = env.nowMs()
        var gone: Set<String> = []
        for name in known where !listed.contains(name) {
            let since = missing[name] ?? now
            missing[name] = since
            if now < since || now - since >= Self.missingMs { gone.insert(name) }
        }
        forget(gone)
        let left = Set(ledger?.files.map(\.name) ?? [])
        missing = missing.filter { left.contains($0.key) && !listed.contains($0.key) }
        guard !missing.isEmpty, recheck == nil else { return }
        recheck = Task {
            await env.sleep(Double(Self.missingMs) / 1000)
            recheck = nil
            await check()
        }
    }

    /// The fingerprint of the vault as it is now; nil without a whole vault.
    @discardableResult private func measure() async -> String? {
        let before = changes, storage = env.storage
        let now = await Task.detached(priority: .utility) { localStoreFingerprint(storage: storage) }.value
        if before == changes { seen = now }
        publish()
        return now
    }

    /// The vault is another than the one last looked at.
    private func changed() {
        changes += 1
        seen = nil
    }

    private func copyKept() -> BackupInfo? {
        guard let ledger, let f = ledger.files.max(by: { $0.ms < $1.ms }) else { return nil }
        return BackupInfo(createdMs: f.ms, storeId: ledger.storeId, items: f.items.map(UInt32.init),
                          device: f.lineage == ledger.lineage ? env.device : nil, passwordOpens: false)
    }

    // MARK: the vault and its ledger

    /// What the engine needs of the vault's root file. Not secret, and readable while the vault is locked.
    private struct Root: Decodable {
        var store_id: String
        var phrase_saved: Bool
    }

    private func root() -> Root? {
        guard let bytes = (try? env.storage.read(name: "root.json")) ?? nil else { return nil }
        return try? JSONDecoder().decode(Root.self, from: bytes)
    }

    /// Looks which vault is here. Another vault gets a ledger of its own (F13); without a vault the last ledger stays in memory.
    @discardableResult private func load() -> Root? {
        let root = root()
        vaultHere = root != nil
        if let root, ledger?.storeId != root.store_id {
            ledger = .load(storeId: root.store_id, in: env.ledgerFolder)
            problem = nil
            missing = [:]
            changed()
        }
        return root
    }

    /// False when the ledger could not be written.
    @discardableResult private func save() -> Bool {
        guard let ledger else { return false }
        return (try? ledger.save(in: env.ledgerFolder)) != nil
    }

    /// Another Apple account: what was up there belongs to the other one. Nothing is deleted (F12).
    private func checkIdentity() {
        guard ledger != nil, let token = env.identity(),
              let data = try? NSKeyedArchiver.archivedData(withRootObject: token, requiringSecureCoding: false) else { return }
        let known = ledger?.cloudIdentity
        guard known != data else { return }
        let same = known.flatMap { try? NSKeyedUnarchiver.unarchivedObject(ofClasses: [type(of: token)], from: $0) as? NSObject }?.isEqual(token) ?? false
        if known != nil, !same {
            ledger?.files = []
            ledger?.gone = nil
            missing = [:]
            ledger?.fingerprint = nil
            ledger?.lastMs = nil
            problem = nil
        }
        ledger?.cloudIdentity = data
        save()
    }

    // MARK: moments

    func start(_ app: AppModel) {
        guard self.app == nil else { return }
        self.app = app
        GroupStorage.didChange = { Task { @MainActor in BackupEngine.shared.noteChange() } }
        for name in [BackupPlaces.changed, .NSUbiquityIdentityDidChange] {
            NotificationCenter.default.publisher(for: name).receive(on: DispatchQueue.main)
                .sink { [weak self] _ in MainActor.assumeIsolated { self?.placeChanged() } }.store(in: &watching)
        }
        // The offline side of the app has no published flag of its own, so every change of the model is looked at, once it is made.
        app.objectWillChange.debounce(for: .milliseconds(100), scheduler: DispatchQueue.main)
            .sink { [weak self] _ in MainActor.assumeIsolated { self?.checkAsk() } }.store(in: &watching)
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let online = path.status == .satisfied
            MainActor.assumeIsolated { self?.networkChanged(online: online) }
        }
        monitor.start(queue: .main)
        network = monitor
        load()
        publish()
        checkAsk()
        kick()
    }

    func phase(_ phase: ScenePhase) {
        switch phase {
        case .active:
            load()
            publish()
            checkAsk()
            kick()
            // AutoFill may have saved something while the app was away, and a kept copy may have been deleted.
            Task { if isOn { await measure() } else { await check() } }
        case .background:
            load()
            guard isOn else { return }
            askForBackgroundTask()
            stopTimer()
            var time = UIBackgroundTaskIdentifier.invalid
            let end = {
                guard time != .invalid else { return }
                UIApplication.shared.endBackgroundTask(time)
                time = .invalid
            }
            time = UIApplication.shared.beginBackgroundTask(withName: "backup") { MainActor.assumeIsolated { end() } }
            kick()
            Task { await self.settled(); end() }
        default: break
        }
    }

    /// The vault was written: a backup follows when the changes stop, or after five minutes while they go on.
    func noteChange() {
        changed()
        guard isOn else { return publish() }
        lastChangeMs = env.nowMs()
        if firstChangeMs == nil { firstChangeMs = lastChangeMs }
        publish()
        guard changeTask == nil else { return }
        changeTask = Task {
            while !Task.isCancelled, let first = firstChangeMs {
                let now = env.nowMs(), at = BackupPolicy.changeDeadline(firstChangeMs: first, lastChangeMs: lastChangeMs)
                guard now < at, now >= first else { break }   // a clock set back never waits
                await env.sleep(Double(at - now) / 1000)
            }
            guard !Task.isCancelled else { return }
            changeTask = nil
            firstChangeMs = nil
            kick()
        }
    }

    /// The next own backup of a large vault, while the app stays open. Every other moment looks too.
    private func hold(untilMs: Int64) {
        held = true
        publish()
        guard changeTask == nil else { return }
        changeTask = Task {
            await env.sleep(Double(max(untilMs - env.nowMs(), 0)) / 1000)
            guard !Task.isCancelled else { return }
            changeTask = nil
            firstChangeMs = nil
            kick()
        }
    }

    private func stopTimer() {
        changeTask?.cancel()
        changeTask = nil
        firstChangeMs = nil
    }

    func networkChanged(online: Bool) {
        defer { offline = !online }
        if online, offline { retry() }
    }

    func placeChanged() {
        checkIdentity()
        publish()
        retry()
        checkSoon()   // also with the backup on: a file may be deleted on another device
        if looking {
            if app == nil || app?.stage == .signedOut { Task { await look() } } else { looking = false }
        }
    }

    private func retry() {
        if problem != nil || newest?.uploaded != true { kick() }
    }

    // MARK: one run at a time

    /// Waits for the run that is busy, with the one more it may still make.
    func settled() async { await run?.value }

    private func kick(force: Bool = false) {
        load()
        guard isOn else { return publish() }
        again = true
        forced = forced || force
        guard run == nil else { return }
        run = Task {
            while again, isOn {
                again = false
                let force = forced
                forced = false
                await backUp(force: force)
                progress = nil
            }
            again = false
            forced = false
            run = nil
            publish()
        }
    }

    private func fail(_ p: BackupProblem) {
        problem = p
        progress = nil
        publish()
    }

    private func show(_ sent: Int64, _ total: Int64) {
        progress = (sent, total)
        publish()
    }

    private func backUp(force: Bool) async {
        load()
        guard isOn else { return }
        checkIdentity()
        held = false
        let place = env.place(), storage = env.storage
        let trouble = await place.problem()
        if trouble == .signedOut { return fail(.signedOut) }
        // First of all: an older file may have arrived since, and then it must not be deleted for a newer one (F7).
        let waited = newest?.uploaded == false
        await noteUploads(place)

        // Nil without a whole vault (erase or Turn on sync halfway, F4): no file, and the older ones stay.
        guard let fingerprint = await measure(), isOn else { return publish() }
        if fingerprint == tooLarge { return fail(.tooLarge) }

        if let last = newest, ledger?.fingerprint == fingerprint {
            let state = await place.state(name: last.name)
            guard isOn else { return }
            // Try again for a file that arrived by now needs no second one.
            if state.isThere, last.uploaded, !force || waited { return await confirmed(last.name, place) }
            if !state.isThere, await isGone(last.name, place) {
                // Someone deleted the last backup in iCloud: it does not count any more.
                forget([last.name])
            } else if !last.uploaded {
                return await waitForUpload(last.name, place)   // the same vault, already handed over: no second file
            }
        }
        guard isOn else { return }

        let last = newest
        guard force || BackupPolicy.due(fingerprint: fingerprint, last: ledger?.fingerprint, lastMs: last?.ms, bytes: last?.bytes ?? 0, nowMs: env.nowMs())
        else {
            guard let last, ledger?.fingerprint != fingerprint else { return publish() }
            return hold(untilMs: last.ms + BackupPolicy.largeIntervalMs)
        }
        // Large files that cannot leave would pile up on the iPhone.
        if !force, let trouble, let last, !last.uploaded, last.bytes > BackupPolicy.largeBytes { return fail(trouble) }
        guard await makeRoom(place) else { return fail(trouble ?? .other) }
        guard isOn else { return }
        await write(fingerprint, to: place)
    }

    /// Files that cannot leave would pile up on the iPhone: the oldest waiting one goes before another is written. False
    /// when it could not go (iCloud deletes nothing offline); the next moment tries again.
    private func makeRoom(_ place: any BackupPlace) async -> Bool {
        func tooMany() -> [String] { ledger.map { BackupPolicy.waitingToRemove($0.files, lineage: $0.lineage) } ?? [] }
        guard !tooMany().isEmpty else { return true }
        await noteUploads(place)   // some may have arrived since
        let names = tooMany()
        guard !names.isEmpty else { return true }
        guard (try? await remove(names, place)) != nil else { return false }
        drop(Set(names))
        return true
    }

    /// Marks waiting files that iCloud has by now.
    private func noteUploads(_ place: any BackupPlace) async {
        let waiting = ledger?.files.filter { !$0.uploaded }.map(\.name) ?? []
        guard !waiting.isEmpty else { return }
        for name in waiting {
            guard await place.state(name: name).isThere, let i = ledger?.files.firstIndex(where: { $0.name == name }) else { continue }
            ledger?.files[i].uploaded = true
        }
        noteLast()
        save()
        publish()
    }

    /// Whether the place answers and does not have the file.
    private func isGone(_ name: String, _ place: any BackupPlace) async -> Bool {
        guard let files = try? await place.list() else { return false }
        return !files.contains { $0.name == name }
    }

    /// iCloud does not list these files any more. They are remembered: `takeBack` counts one again when it shows up.
    private func forget(_ names: Set<String>) {
        guard !names.isEmpty, let l = ledger else { return }
        let earlier = (l.gone ?? []).filter { !names.contains($0.name) }
        drop(names)
        ledger?.gone = Array((earlier + l.files.filter { names.contains($0.name) }).suffix(20))
        save()
    }

    /// These files were deleted here.
    private func drop(_ names: Set<String>) {
        guard !names.isEmpty else { return }
        // The fingerprint belongs to the newest file.
        if let newest, names.contains(newest.name) { ledger?.fingerprint = nil }
        ledger?.files.removeAll { names.contains($0.name) }
        ledger?.gone?.removeAll { names.contains($0.name) }
        noteLast()
        save()
    }

    /// Every delete of the engine goes through here.
    private func remove(_ names: [String], _ place: any BackupPlace) async throws {
        removedHere.formUnion(names)
        do { try await place.remove(names: names) } catch {
            removedHere.subtract(names)   // they may still be there, and then count again; what did go is found missing
            throw error
        }
    }

    private func noteLast() {
        guard let l = ledger else { return }
        ledger?.lastMs = l.files.filter { $0.lineage == l.lineage && $0.uploaded }.map(\.ms).max().map { min($0, env.nowMs()) }
    }

    private func write(_ fingerprint: String, to place: any BackupPlace) async {
        // The lineage is on disk before a file carries it, or a restart could not tell its own files.
        guard let before = ledger, save() else { return fail(.other) }
        show(0, 0)
        let now = env.nowMs()
        // Always newer than the one before, also when the clock was set back: the newest files are the ones that are kept.
        var ms = max(now, (newest?.ms ?? 0) + 1000)
        let temp = env.temp, storage = env.storage, device = env.device
        let file = temp.appendingPathComponent(UUID().uuidString + "." + BackupFolder.ext)
        defer { try? FileManager.default.removeItem(at: temp) }
        let info: BackupInfoFfi
        do {
            info = try await Task.detached(priority: .utility) {
                let fm = FileManager.default
                try? fm.removeItem(at: temp)   // what a killed run left
                try fm.createDirectory(at: temp, withIntermediateDirectories: true,
                                       attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
                return try localBackupWriteFile(storage: storage, path: file.path, nowMs: now, device: device, wordsOnly: true)
            }.value
        } catch {
            guard case PassFfiError.Failed(let code) = error else { return fail(.other) }
            switch BackupError(rawValue: code) {
            case .emptyStore, .noLocalVault: progress = nil; return publish()
            case .storeBusy: progress = nil; return noteChange()   // it keeps changing: after the changes
            case .tooLarge: tooLarge = fingerprint; return fail(.tooLarge)
            default: return fail(.other)
            }
        }
        // Turned off, or another vault or a restore came in while it was written: this file is nobody's.
        guard isOn, info.storeId == ledger?.storeId, before.storeId == ledger?.storeId, before.lineage == ledger?.lineage else { return }

        let bytes = BackupFolder.size(file)
        var name = ""
        do {
            var tries = 0
            while true {
                name = BackupPolicy.fileName(ms: ms, lineage: before.lineage)
                do { try await place.put(file, name: name); break }
                catch BackupError.alreadyExists where tries < 5 { tries += 1; ms += 1000 }
            }
        } catch { return fail(error as? BackupProblem ?? .other) }

        guard ledger?.storeId == before.storeId else { return }
        ledger?.add(.init(name: name, ms: ms / 1000 * 1000, bytes: bytes, lineage: before.lineage, items: info.items.map(Int.init),
                          uploaded: false, verified: true, fingerprint: fingerprint))   // core read it back before it gave the file
        if ledger?.lineage == before.lineage { ledger?.fingerprint = fingerprint }
        save()
        await waitForUpload(name, place)
    }

    private func waitForUpload(_ name: String, _ place: any BackupPlace) async {
        var moved = env.nowMs(), sent: Int64 = -1
        while isOn {
            switch await place.state(name: name) {
            case .uploaded, .remote, .downloading:
                return await confirmed(name, place)
            case .failed(let p):
                guard isOn else { return }
                fail(p)
                // Never-uploaded older files may make room; what is uploaded stays (F7).
                if p == .full {
                    await noteUploads(place)
                    await prune(place)
                }
                return
            case .uploading(let now, let total):
                if now != sent { sent = now; moved = env.nowMs() }
                show(now, total)
            case .local:
                show(0, ledger?.files.first { $0.name == name }?.bytes ?? 0)
            }
            let still = env.nowMs() - moved
            if still < 0 || still > Self.uploadWaitMs { break }
            await env.sleep(1)
        }
        // iOS goes on with it. problem stays as it was until the place says otherwise.
        progress = nil
        publish()
    }

    private func confirmed(_ name: String, _ place: any BackupPlace) async {
        guard let i = ledger?.files.firstIndex(where: { $0.name == name }), let ms = ledger?.files[i].ms else { return }
        ledger?.files[i].uploaded = true
        ledger?.lastMs = min(ms, env.nowMs())
        problem = nil
        save()
        await prune(place)
        progress = nil
        publish()
    }

    /// Removes what the policy allows. A file that could not go stays in the ledger and is tried again after the next backup.
    private func prune(_ place: any BackupPlace) async {
        guard let l = ledger else { return }
        let names = BackupPolicy.toRemove(l.files, lineage: l.lineage, nowMs: env.nowMs())
        guard !names.isEmpty, (try? await remove(names, place)) != nil, ledger?.storeId == l.storeId else { return }
        ledger?.files.removeAll { names.contains($0.name) }
        save()
    }

    func backUpNow() { kick(force: true) }

    // MARK: yes, no, off

    /// A yes is refused while the 12 words are not marked as saved: without them nobody opens the copy.
    func answer(_ on: Bool) {
        guard let root = load(), !on || root.phrase_saved else { return }
        ledger?.answer = on ? .yes : .no
        needsAsk = false
        if !on { stop() }
        save()
        publish()
        if on {
            askForBackgroundTask()
            kick()
        }
    }

    private func stop() {
        stopTimer()
        problem = nil
        held = false
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.taskId)
    }

    func turnOff(deleteCopies: Bool) async {
        load()
        guard ledger != nil else { return }
        ledger?.answer = .no
        await stopped(deleteCopies)
    }

    /// The vault was erased or went into an account. The next vault, also this one from a backup, is asked again.
    func vaultGone(deleteCopies: Bool) async {
        load()
        guard ledger != nil else { return }
        ledger?.answer = .unasked
        needsAsk = false
        await stopped(deleteCopies)
    }

    // MARK: the backup that Turn on sync leaves

    /// The store id of the vault that went into an account and whose backup nobody was asked about yet.
    private static let askOldKey = "pass.askOldBackup"

    /// Which vault is here, just before Turn on sync takes it off this iPhone: the ledger in memory can still be the one of
    /// a vault that was removed earlier.
    func noteVault() { load() }

    /// The account holds the vault now: its backup stops. Nobody waits for a run that is still ending, as iCloud can be slow
    /// and the account's key is not sealed yet. Until `oldBackupAnswered` the question stands, also after a restart.
    func movedToAccount() {
        let had = hasCopies
        rememberOldBackup()
        Task {
            await vaultGone(deleteCopies: false)
            if !had, !vaultHere { rememberOldBackup() }   // the very first file was handed over while the run ended
        }
    }

    private func rememberOldBackup() {
        guard hasCopies, let ledger else { return oldBackupAnswered() }
        UserDefaults.standard.set(ledger.storeId, forKey: Self.askOldKey)
    }

    func oldBackupAnswered() { UserDefaults.standard.removeObject(forKey: Self.askOldKey) }

    var oldBackupNoted: Bool { UserDefaults.standard.string(forKey: Self.askOldKey) != nil }

    /// Whether the question is still to be asked. After a restart the vault is gone and nothing loaded its ledger, so that
    /// happens here. With an offline vault on this iPhone again, or without files, there is nothing left to ask.
    func oldBackupWaits() async -> Bool {
        guard let id = UserDefaults.standard.string(forKey: Self.askOldKey) else { return false }
        load()
        guard !vaultHere else { oldBackupAnswered(); return false }
        if ledger?.storeId != id { ledger = .load(storeId: id, in: env.ledgerFolder) }
        await noteUploads(env.place())   // it may have reached iCloud since: the question says where the backup is
        publish()
        if !hasCopies { oldBackupAnswered() }
        return hasCopies
    }

    private func stopped(_ delete: Bool) async {
        stop()
        save()
        publish()
        await settled()
        // On again in the meantime: nothing is deleted under a running backup.
        if delete, !isOn { await removeCopies() }
        publish()
    }

    /// Deletes the files this installation wrote and the one it was restored from, no other phone's. What could not be
    /// deleted stays listed (F15).
    private func removeCopies() async {
        checkIdentity()
        guard let l = ledger else { return }
        let place = env.place()
        guard let there = try? await place.list() else { return }
        let files = there.filter(l.isOurs)
        let names = Set(files.map(\.name) + l.files.map(\.name) + (l.gone ?? []).map(\.name))
        var left: Set<String> = []
        do { try await remove(names.sorted(), place) }
        catch { left = (try? await place.list()).map { names.intersection($0.map(\.name)) } ?? names }

        guard ledger?.storeId == l.storeId else { return }
        drop(names.subtracting(left))
        for f in files where left.contains(f.name) && ledger?.files.contains(where: { $0.name == f.name }) == false {
            ledger?.files.append(.init(name: f.name, ms: f.ms, bytes: f.bytes, lineage: f.lineage, items: nil, uploaded: true, verified: false))
        }
        save()
    }

    /// The vault that is here came out of a backup: from now on it writes files of its own lineage (F8, F13).
    /// `fingerprint`: of the vault as it came out of the file. Until the first change that file holds all of it.
    func restored(from file: BackupFile?, fingerprint: String? = nil) {
        stopTimer()
        guard load() != nil, var l = ledger else { return }
        for old in [l.lineage, file?.lineage].compactMap({ $0 }) where !l.restoredFrom.contains(old) { l.restoredFrom.append(old) }
        if let file, !l.files.contains(where: { $0.name == file.name }) {
            l.files.append(.init(name: file.name, ms: file.ms, bytes: file.bytes, lineage: file.lineage, items: nil, uploaded: true, verified: false))
        }
        if let file, let fingerprint, let i = l.files.firstIndex(where: { $0.name == file.name }) { l.files[i].fingerprint = fingerprint }
        l.lineage = BackupLedger.newLineage()
        l.fingerprint = nil
        l.lastMs = nil
        ledger = l
        changed()
        problem = nil
        save()
        publish()
        checkAsk()
        kick()
        Task { await measure() }
    }

    // MARK: the question

    /// Only over an open offline vault, and not over another sheet or cover: Turn on sync, sign-up and Go offline are
    /// those, so the question waits until they are closed. Once asked it stays until an answer or a lock.
    private func checkAsk() {
        guard let app, app.stage == .unlocked, app.localUnlocked, !app.upgradeResume else {
            askTask?.cancel()
            askTask = nil
            if needsAsk { needsAsk = false }
            if vaultHere { load(); publish() }   // erased, or moved into an account
            return
        }
        guard !needsAsk, askTask == nil else { return }
        if !vaultHere { load(); publish() }
        guard vaultHere, ledger?.answer == .unasked else { return }
        askTask = Task { [weak self] in
            while !Task.isCancelled, Self.covered() { try? await Task.sleep(for: .seconds(1)) }
            guard let self, !Task.isCancelled else { return }
            askTask = nil
            if vaultHere, ledger?.answer == .unasked, app.stage == .unlocked, app.localUnlocked, !app.upgradeResume { needsAsk = true }
        }
    }

    static func covered() -> Bool {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
            .contains { $0.rootViewController?.presentedViewController != nil }
    }

    // MARK: what is in iCloud, for Welcome

    func lookForBackups() async {
        looking = true   // on a new iPhone the first answer is often empty: placeChanged looks again
        await look()
    }

    private func look() async {
        let place = env.place()
        let files: [BackupFile]
        do { files = try await place.list() }
        catch {
            if error as? BackupProblem == .signedOut { found = [] }
            return
        }
        func shown() -> [BackupFile] { files.map { var f = $0; f.info = peeked[f.url] ?? nil; return f } }
        found = shown()
        // The model is inside the file. A damaged one stays listed without it.
        for file in files.prefix(5) where !peeked.keys.contains(file.url) && file.bytes <= BackupPolicy.largeBytes {
            guard let copy = try? await place.fetch(file, progress: { _ in }) else { continue }
            let info = await Task.detached(priority: .userInitiated) {
                defer { try? FileManager.default.removeItem(at: copy.deletingLastPathComponent()) }
                return try? localBackupPeekFile(path: copy.path)
            }.value
            peeked[file.url] = .some(info.map {
                BackupInfo(createdMs: $0.createdMs, storeId: $0.storeId, vaults: $0.vaults, items: $0.items, attachments: $0.attachments,
                           device: $0.device, passwordOpens: $0.passwordOpens)
            })
            // Another look may have found more in the meantime.
            found = found.map { var f = $0; f.info = peeked[f.url] ?? nil; return f }
        }
    }

    // MARK: in the background, with the vault locked

    private nonisolated static let taskId = (Bundle.main.bundleIdentifier ?? "io.beebeeb.pass.ios") + ".backup"

    func registerBackgroundTask() {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: Self.taskId, using: .main) { task in
            MainActor.assumeIsolated { BackupEngine.shared.runInBackground(task) }
        }
    }

    private func askForBackgroundTask() {
        let request = BGProcessingTaskRequest(identifier: Self.taskId)
        request.requiresNetworkConnectivity = true
        request.earliestBeginDate = Date(timeIntervalSinceNow: 3600)
        try? BGTaskScheduler.shared.submit(request)   // refused on a simulator
    }

    private func runInBackground(_ task: BGTask) {
        load()
        guard isOn else { return task.setTaskCompleted(success: true) }
        askForBackgroundTask()   // each request runs once
        var open = true
        let end = { (ok: Bool) in
            guard open else { return }
            open = false
            task.setTaskCompleted(success: ok)
        }
        task.expirationHandler = { DispatchQueue.main.async { end(false) } }
        kick()
        Task { await self.settled(); end(self.problem == nil) }
    }
}

private extension CloudState {
    /// iCloud has the file.
    var isThere: Bool {
        switch self {
        case .uploaded, .remote, .downloading: return true
        case .local, .uploading, .failed: return false
        }
    }
}

/// The iPhone's model for the backup file, never the owner's name for it.
enum BackupDevice {
    static let model = name(identifier)

    private static var identifier: String {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] { return simulated }
        var info = utsname()
        uname(&info)
        return withUnsafeBytes(of: &info.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
    }

    /// "iPhone" for a model this version does not know.
    static func name(_ identifier: String) -> String { names[identifier].map { "iPhone " + $0 } ?? "iPhone" }

    private static let names = [
        "iPhone12,1": "11", "iPhone12,3": "11 Pro", "iPhone12,5": "11 Pro Max", "iPhone12,8": "SE (2nd generation)",
        "iPhone13,1": "12 mini", "iPhone13,2": "12", "iPhone13,3": "12 Pro", "iPhone13,4": "12 Pro Max",
        "iPhone14,4": "13 mini", "iPhone14,5": "13", "iPhone14,2": "13 Pro", "iPhone14,3": "13 Pro Max", "iPhone14,6": "SE (3rd generation)",
        "iPhone14,7": "14", "iPhone14,8": "14 Plus", "iPhone15,2": "14 Pro", "iPhone15,3": "14 Pro Max",
        "iPhone15,4": "15", "iPhone15,5": "15 Plus", "iPhone16,1": "15 Pro", "iPhone16,2": "15 Pro Max",
        "iPhone17,3": "16", "iPhone17,4": "16 Plus", "iPhone17,1": "16 Pro", "iPhone17,2": "16 Pro Max", "iPhone17,5": "16e",
        "iPhone18,3": "17", "iPhone18,1": "17 Pro", "iPhone18,2": "17 Pro Max", "iPhone18,4": "Air", "iPhone18,5": "17e",
    ]
}
