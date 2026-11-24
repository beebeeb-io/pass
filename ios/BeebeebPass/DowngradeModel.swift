import Foundation
import SwiftUI

/// po-i7: "Go offline" / "Keep a copy on this iPhone". Account mode -> a local vault set on this iPhone.
/// The crate does the copy and the verify (`downgrade_plan` / `downgrade_run`); this holds screen state.
/// The hand-off is `finish`: `AppModel.signOut` (account path), then the new local vault opens with the new password.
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
    private var password = ""
    private let session: PassSession
    private let note = "The copy failed and nothing was kept on this iPhone. Your account is unchanged. Try again."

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
    func run(password pw: String) async {
        guard let p = plan else { return }
        error = nil; step = .running; done = 0; total = UInt64(itemsPlanned)
        let ids = p.vaults.map(\.id), s = session
        let sink = Progress { [weak self] d, t in Task { @MainActor in self?.done = d; self?.total = max(t, 1) } }
        do {
            let r = try await Task.detached {
                try s.downgradeRun(storage: GroupStorage.shared, password: pw, vaultIds: ids, progress: sink)
            }.value
            report = r; copiedIds = ids; password = pw
            // The session is the new local vault now: its 12 words are the NEW master key.
            words = (try? s.localPhraseWords()) ?? []
            step = .report
        } catch {
            let raw = AppModel.message(error)
            self.error = raw.contains("already_exists") ? "This iPhone already has an offline vault." : raw.contains("verify") ? note : raw
            step = .password
        }
    }

    func markPhraseSaved() throws { try session.localMarkPhraseSaved() }

    /// The end: sign out of the account (existing path), open the new local vault, turn Face ID on if asked.
    /// Runs after the verified report only. The screens are gone by then (the stage changes), so `app` does the rest.
    func finish(_ app: AppModel) async {
        guard report != nil, !finishing else { return }
        finishing = true
        let pw = password, face = wantFaceId
        await app.signOut()
        password = ""
        // The sign-out removed every account key and Face ID item on this iPhone; the local vault opens with the new password.
        _ = await app.localUnlockPassword(pw)
        guard face, app.localUnlocked else { return }
        let s = app.session
        _ = await Task.detached { () -> Bool in
            do {
                let secret = try KeyStore().localFaceIdEnable()
                do { try s.localAddSecret(credential: "face-id", secret: secret) }
                catch { KeyStore().localFaceIdDisable(); throw error }
                return true
            } catch { return false }
        }.value
    }
}
