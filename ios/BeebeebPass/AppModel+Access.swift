import BeebeebWide
import Combine
import Foundation

extension AppModel {
    var access: PassAccessStore { .shared }

    /// The offline vault writes always; on an account the plan says (nil, the older server: full).
    var mayWrite: Bool { localUnlocked || PassAccessStore.allowsWrites }

    /// The plan ended in offline: lists and items are refused, only what has a copy here stays.
    var syncStopped: Bool { !localUnlocked && access.state == .offline }

    /// Above the list: the plan ended, this iPhone still has all or some of the vaults (`readOnly` is the ended session, not the plan).
    var planLine: Bool { !localUnlocked && !readOnly && !mayWrite && !access.noCopy }

    /// From `init`, once: the fetch hooks, the store into the views, and the ask after a purchase.
    func startAccess() {
        fetch.stops = PassAccessStore.stops
        fetch.refused = PassAccessStore.refused
        access.reload()
        access.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &accessBag)
        access.changed = { [weak self] in self?.accessChanged() }
        access.refusal = { [weak self] in
            guard let self, Date().timeIntervalSince(self.planAsked) > 60 else { return }
            Task { await self.askPlan() }
        }
        plans.$delivered.dropFirst().sink { [weak self] _ in
            Task { @MainActor in await self?.askPlan() }
        }.store(in: &accessBag)
    }

    /// Asks the server what the plan allows and hears its answer. Also the way back after paying again.
    func askPlan() async {
        guard stage == .unlocked, !localUnlocked, !readOnly, debugStageName == nil else { return }
        planAsked = Date()
        let s = session
        do {
            let j = try await Task.detached(priority: .utility) { try s.applePlanState() }.value
            guard session === s, stage == .unlocked, !localUnlocked, !readOnly else { return }
            access.heard(j)
            if mayWrite, error == Self.planExpiredCopy { error = nil }
        } catch {
            guard session === s, stage == .unlocked, !localUnlocked, !readOnly else { return }
            await refusedOutsideLoad(error)
        }
        guard session === s, stage == .unlocked, !localUnlocked, !readOnly else { return }
        if mayWrite, PassAccessStore.wasEnded, await copyEverything() == nil {
            PassAccessStore.wasEnded = false
            saveWaitingAfterNewVault()
            ensureKeyEntryLater(s)   // the unlock left the entry Beebeeb Pass alone while the plan had ended
        }
    }

    /// The state changed: the session learns it, live sync rechecks, Trash stops counting the days and, in offline, what has no
    /// copy here leaves the screen. It closes no sheet: an open editor stays.
    func accessChanged() {
        let s = session, st = access.state
        Task.detached(priority: .utility) { s.setPassState(state: st) }
        live.accessChanged()
        if !mayWrite { TrashSweep.shared.pauseWatch(self) }
        if syncStopped { Task { await loadVaults() } }
    }

    /// All of every vault into the copies on this iPhone, or nothing: a copy is never written over with a part.
    func copyEverything() async -> String? {
        guard stage == .unlocked, !localUnlocked, !readOnly, !copying else { return nil }
        copying = true
        defer { copying = false }
        let s = session
        do {
            let all = try await Task.detached(priority: .userInitiated) { () throws -> [ItemCache.Pulled] in
                let r = try Self.accountVaults(s)
                guard r.live else { throw FetchError.Network(message: "offline") }
                return try r.list.map { try ItemCache.everything(session: s, vaultId: $0.id) }
            }.value
            guard session === s else { return nil }
            await Task.detached(priority: .userInitiated) { for p in all { p.persist() } }.value   // seals through the session, which a request can hold
            guard session === s, stage == .unlocked else { return Self.offlineCopy }   // locked meanwhile: not everything was written, the next askPlan does it again
            VaultIndex.shared.forgetHeld()
            shownRevision = nil
            await loadVaults()
            await VaultIndex.shared.refresh(app: self)
            return nil
        } catch {
            return Self.message(error)
        }
    }

    /// Asks the server to open the reads for a while (`openExport`), then counts 55 minutes here.
    func openReads(_ token: String?) async -> String? {
        let s = session
        do {
            _ = try await Task.detached(priority: .userInitiated) { try s.openExport(confirmToken: token ?? "") }.value
            PassAccessStore.openReads()
            return nil
        } catch {
            return Self.message(error)
        }
    }

    /// The sign-out text: in offline with a copy here it is another one than on a full account.
    func signOutText(_ today: String) -> String {
        if syncStopped && !access.noCopy {
            return String(localized: "This copy goes from this \(BBDevice.word). Your vaults stay in your account. To see them here again, choose a plan or get one copy.")
        }
        return today
    }

    func choosePlan() { showPlanPaywall() }
}
