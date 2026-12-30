import BeebeebWide
import Foundation
import LocalAuthentication
import Security
import SwiftUI

#if DEBUG
extension AppModel {
    /// State mapping of the review fixes (2), (3), (5), run with BB_DEBUG_INVITE_CHECK=1; returns what is wrong.
    @MainActor static func stateCheck() -> [String] {
        var bad: [String] = []
        func eq<T: Equatable>(_ a: T, _ b: T, _ what: String) { if a != b { bad.append("\(what): \(a) != \(b)") } }
        eq(canLoadVaults(stage: .locked), false, "no reload while locked")
        eq(canLoadVaults(stage: .unlocked), true, "reload while unlocked")
        let a = VaultInfo(id: "a", name: "A", icon: nil)
        eq(leftMarker(vanished: a, shared: []), nil, "own vault that vanished is not left")
        eq(leftMarker(vanished: a, shared: ["a"]), a, "shared vault that vanished is left")
        eq(calm("http 409: {\"error\":\"x\"}"), "Something went wrong. Nothing was changed. Try again in a moment.", "raw http text is hidden")
        eq(calm("bad format"), "Something went wrong. Nothing was changed. Try again in a moment.", "bad format is hidden")
        let m = ShareModel()
        m.scopeOwner(to: "A")
        m.vaultInvites = [InviteRow(id: "i1", vaultId: "A", status: "pending")]
        m.gone = [InviteRow(id: "i2", vaultId: "A", status: "declined")]
        m.ownerNotice = InviteNotice(kind: .info, title: "t", text: "t", id: "o")
        m.ownerSeen = ["i1": m.vaultInvites[0]]
        eq(m.scopeOwner(to: "A"), false, "same vault keeps its invites")
        eq(m.vaultInvites.count, 1, "same vault keeps its invites (count)")
        eq(m.scopeOwner(to: "B"), true, "other vault clears")
        eq(m.vaultInvites.count + m.gone.count + m.ownerSeen.count, 0, "vault B starts empty")
        eq(m.ownerNotice == nil, true, "vault B has no notice")
        return bad
    }
}
#endif

#if DEBUG
extension AppModel {
    /// DEBUG only: opens the stage a frame shows with demo data (no real words, nothing stored).
    func applyDebugStage() {
        guard let n = debugStage else { return }
        let demo = ["harbor", "maple", "quiet", "lantern", "orbit", "copper", "meadow", "ribbon", "atlas", "velvet", "thunder", "pebble"]
        switch n {
        case "master-demo": localWords = demo; localChallenge = [3, 7, 11]; stage = .localSetup(.master)
        case "faceid", "faceid-unavailable": stage = .localSetup(.faceId)
        case "autofill-offer": stage = .autofillOffer
        case "autofill-local": stage = .localSetup(.autofill)
        case "import": stage = .localSetup(.importFiles)
        case _ where n.hasPrefix("import-"): stage = .localSetup(.importFiles)
        case "lock-race-check", "lock-race-check-broken":   // pa-112 proof: logs the identity count after a lock during a sync
            Task { let n = await PasskeyIdentities.debugLockRaceCheck(broken: n.hasSuffix("broken")); NSLog("pa112-lock-race identities=%d", n) }
        case "passkey-register": Task { await debugRegisterPasskey() }   // po-i16 real check (PasskeyIdentities.swift)
        case "usage-roundtrip": Task { await debugUsageRoundtrip() }   // task 57 real check (VaultViews.swift)
        case "demo-vaults": Task { await debugDemoVaults() }   // pass-ios-design-1pw 02 (DemoVaults.swift)
        case "unlock-local": Task { _ = await localUnlockPassword("debug-pw-1234") }   // po-i13 real check: opens the seeded vault
        case "demo-vaults-faceid":   // pii-10: demo-vaults, then the Face ID secret for the demo offline vault
            Task { await debugDemoVaults(); await debugLocalEnableFaceId() }
        case "unlock-local-faceid":   // pii-10: unlock the seeded vault, then store the Face ID secret (no proof; simulator)
            Task { _ = await localUnlockPassword("debug-pw-1234"); await debugLocalEnableFaceId() }
        case "fresh-local":   // a fresh offline vault with no items (empty states); made if missing
            Task {
                if !localExists(storage: GroupStorage.shared) { GroupStorage.seedDebugVault() }
                _ = await localUnlockPassword("debug-pw-1234")
            }
        case _ where n.hasPrefix("drive-") || n.hasPrefix("continue-") || n.hasPrefix("linked-"):
            applyDriveDebugStage(n)
        case _ where n.hasPrefix("lock-"): stage = .localLocked
        case "session-ended": stage = .locked; sessionEnded = true   // PI-02d
        case "session-ended-open": stage = .unlocked; askSignIn = true
        case "plan-gate": email = "ann@beebeeb.io"; planGate = true; stage = .recovery   // the plans page, with the prices of the test scheme
        case "set-up-device": email = "ann@beebeeb.io"; stage = .recovery
        default: break
        }
    }
}

extension AppModel {
    /// pass-drive-signin stages (06 captures with these; 05 keeps them). Demo card for demo@beebeeb.io.
    fileprivate func applyDriveDebugStage(_ n: String) {
        let card = DriveCard(email: "demo@beebeeb.io", initial: "D", faceID: n != "drive-card-passcode", app: "Drive", userId: "demo", holder: nil)
        let stageCard = n == "continue-prompting-passcode" ? DriveCard(email: card.email, initial: card.initial, faceID: false, app: card.app, userId: card.userId, holder: nil) : card
        switch n {
        case "drive-card", "drive-card-passcode": stage = .signedOut; showSignIn = true; driveCard = card
        case "drive-first-launch": stage = .signedOut; showSignIn = true; driveCard = card   // sign-in with the card instead of Welcome
        case "continue-prompting": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .prompting
        case "continue-prompting-passcode": stage = .signedOut; showSignIn = true; driveCard = DriveCard(email: card.email, initial: card.initial, faceID: false, app: card.app, userId: card.userId, holder: nil); continueState = .prompting
        case "continue-failed": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .failed
        case "continue-cancelled": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .cancelled
        case "continue-offline": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .offline
        case "continue-not-enabled": stage = .signedOut; showSignIn = true; driveCard = card; continueState = .notEnabled
        case "linked-lock": email = card.email; stage = .locked
        case "linked-lock-failed": email = card.email; stage = .locked; faceIdFailed = true
        case "linked-gone": stage = .signedOut; showSignIn = true; error = "Sign in again to open Pass"
        default: break
        }
        // detectAccount() (App.swift .task) clears the card when no other app is signed in (simulator); put it back.
        if n.hasPrefix("drive-") || n.hasPrefix("continue-") {
            Task { @MainActor in try? await Task.sleep(nanoseconds: 1_000_000_000); self.driveCard = self.driveCard ?? stageCard }
        }
    }
}
#endif
