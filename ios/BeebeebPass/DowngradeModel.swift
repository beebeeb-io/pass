import Foundation
import SwiftUI

/// po-i7: "Go offline" / "Keep a copy on this iPhone". Account mode -> a local vault set on this iPhone.
/// The crate does the copy and the verify (`downgrade_plan` / `downgrade_run`); this holds screen state.
/// The hand-off is `AppModel.handOffToLocal`, right after the copy; `finish` only adds Face ID and closes the flow.
enum DowngradeStep: Equatable { case plan, password, running, report, phrase, faceId }

private final class Progress: ProgressSink, @unchecked Sendable {
    let onTick: @Sendable (UInt64, UInt64) -> Void
    init(_ f: @escaping @Sendable (UInt64, UInt64) -> Void) { onTick = f }
    func onProgress(done: UInt64, total: UInt64) { onTick(done, total) }
}

@MainActor
final class DowngradeModel: ObservableObject {
    @Published var step: DowngradeStep = .plan
    @Published var plan: DowngradePlanFfi?
    @Published var report: VerifyReportFfi?
    @Published var done: UInt64 = 0
    @Published var total: UInt64 = 0
    @Published var words: [String] = []
    @Published var error: String?
    @Published var busy = false
    @Published var finishing = false
    @Published var wantFaceId = false
    /// Owned vaults copied; shared vaults are never in the run.
    private(set) var copiedIds: [String] = []
    private let session: PassSession
    private let note = String(localized: "The copy failed and nothing was kept on this iPhone. Your account is unchanged. Try again.")

    init(session: PassSession) { self.session = session }

    var itemsPlanned: Int { Int((plan?.vaults ?? []).reduce(0) { $0 + $1.items }) }
    var sharedSkipped: [SkippedVaultFfi] { plan?.skippedShared ?? [] }

    func loadPlan() async {
        error = nil; busy = true; defer { busy = false }
        let s = session
        do { plan = try await Task.detached { try s.downgradePlan() }.value }
        catch { self.error = AppModel.message(error) }
    }

    /// Password step Continue: runs the copy with progress, then shows the verified report.
    func run(password pw: String, app: AppModel) async {
        // A second tap can land before the button leaves the screen. Its run would fail on the vault the first one made
        // and bring back this step, over the new master key.
        guard step == .password, let p = plan else { return }
        error = nil; step = .running; done = 0; total = UInt64(itemsPlanned)
        let ids = p.vaults.map(\.id), s = session
        let sink = Progress { [weak self] d, t in Task { @MainActor in self?.done = d; self?.total = max(t, 1) } }
        app.offlineCopyBegan()
        do {
            let r = try await Task.detached {
                // Passwords AutoFill could not save in a vault that is not copied (a shared one) go to the first own vault, all of them.
                // `handOffToLocal` writes it there with the others.
                let left = UnsavedLogins.outside(ids, session: s)
                let r = try s.downgradeRun(storage: GroupStorage.shared, password: pw, vaultIds: ids, progress: sink)
                // The copied entry "Beebeeb Pass" gets this copy's own 12 words at once, before anything else can stop the app. The
                // session is the local vault by now, so nothing goes to the account. A failure is made good by the next unlock.
                _ = try? s.ensureKeyEntry(words: nil, accountPassword: nil)
                if let vault = ids.first, !left.isEmpty, (try? s.listVaults()) != nil { UnsavedLogins.move(left, to: vault, asNew: true, session: s) }
                return r
            }.value
            report = r; copiedIds = ids
            // The session is the new local vault: the account sign-out happens now, not at the end of the flow.
            await app.handOffToLocal()
            guard app.localUnlocked else { return }   // locked meanwhile: this flow is gone, Settings shows the words later
            // The session is the new local vault now: its 12 words are the NEW master key.
            words = (try? s.localPhraseWords()) ?? []
            step = .report
        } catch {
            // The core's code decides the sentence, and only when `AppModel.message` had no sentence of its own for
            // it (it then hands the code back as it came).
            let shown = AppModel.message(error)
            var code = ""
            if case PassFfiError.Failed(let m) = error, m == shown { code = m }
            self.error = code.contains("already_exists") ? String(localized: "This iPhone already has an offline vault.")
                : code.contains("verify") ? note : shown
            step = .password
            app.offlineCopyEnded()
        }
    }

    /// Phrase step Continue: the crate needs the unlocked local session. A refusal shows here and the step stays.
    func markPhraseSaved() throws { try session.localMarkPhraseSaved() }

    /// Returns true when the flow may move on to Face ID.
    func continueFromPhrase() -> Bool {
        do { try markPhraseSaved(); error = nil; return true }
        catch { self.error = AppModel.message(error); return false }
    }

    /// The end: the local vault is already open (handed off after the copy); turn Face ID on if asked.
    /// Returns when done, so the flow can close.
    func finish(_ app: AppModel) async {
        guard report != nil, !finishing else { return }
        finishing = true
        guard wantFaceId, app.localUnlocked else { return }
        let s = app.session
        _ = await Task.detached { () -> Bool in
            do {
                var secret = try KeyStore().localFaceIdEnable()
                defer { KeyStore.wipe(&secret) }
                do { try s.localAddSecret(credential: "face-id", secret: secret) }
                catch { KeyStore().localFaceIdDisable(); throw error }
                return true
            } catch { return false }
        }.value
    }
}
