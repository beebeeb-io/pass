import BeebeebWide
import SwiftUI

private struct DeleteCopiesAsk: ViewModifier {
    @Binding var isPresented: Bool
    let then: (_ delete: Bool) -> Void
    @State private var asking = false
    /// As it was when the question came up: the engine reports again once the vault is gone.
    @State private var inCloud: BackupInCloud = .nothing
    /// After Turn on sync the vault is gone already: nothing is left to say whether it had newer changes.
    @State private var vaultHere = true

    func body(content: Content) -> some View {
        content
            .onChange(of: isPresented) { _, p in
                guard p else { return }
                if BackupEngine.shared.hasCopies {
                    inCloud = BackupEngine.shared.inCloud
                    vaultHere = BackupEngine.shared.vaultHere
                    asking = true
                } else { isPresented = false; then(false) }
            }
            // An alert, not a confirmationDialog: iOS 26 draws that as a popover at the button and leaves Cancel out.
            .alert(title, isPresented: $asking) {
                Button("Keep") { isPresented = false; then(false) }.accessibilityIdentifier("backup-copies-keep")
                Button("Delete", role: .destructive) { isPresented = false; then(true) }.accessibilityIdentifier("backup-copies-delete")
                Button("Cancel", role: .cancel) { isPresented = false }.accessibilityIdentifier("backup-copies-cancel")
            } message: {
                Text(verbatim: message)
            }
    }

    private var title: String {
        switch inCloud {
        case .nothing, .waiting: return String(localized: "Also delete the backup?")
        case .outdated, .current: return String(localized: "Also delete the backup in iCloud?")
        }
    }

    private var message: String {
        let opens = String(localized: "A backup you keep still opens with this vault's 12 words.")
        switch inCloud {
        case .nothing, .waiting: return BackupCopy.waiting
        case .outdated(let date): return (vaultHere ? BackupCopy.outdated(date) : BackupCopy.from(date)) + " " + opens
        case .current: return opens
        }
    }
}

/// After Remove the vault's screens are gone, so the app root says that its backup could not be deleted.
private struct BackupDeleteFailedHost: ViewModifier {
    @ObservedObject private var engine = BackupEngine.shared
    func body(content: Content) -> some View { content.backupDeleteFailed(isPresented: $engine.deleteFailed) }
}

extension View {
    /// Attach once at the app root.
    func backupDeleteFailedHost() -> some View { modifier(BackupDeleteFailedHost()) }

    /// The same words as at the end of Turn on sync.
    func backupDeleteFailed(isPresented: Binding<Bool>, then: @escaping () -> Void = {}) -> some View {
        alert("Couldn't delete the backup", isPresented: isPresented) {
            Button("OK", action: then)
        } message: {
            Text("It is still in iCloud. You can delete it in the Files app, in iCloud Drive, folder Pass.")
        }
    }

    /// "Also delete the backup in iCloud?" with Keep, Delete and Cancel. Cancel stops the whole action (`then` is not
    /// called). Without copies `then(false)` runs at once.
    func deleteCopiesAsk(isPresented: Binding<Bool>, then: @escaping (_ delete: Bool) -> Void) -> some View {
        modifier(DeleteCopiesAsk(isPresented: isPresented, then: then))
    }
}

enum BackupCopy {
    /// The line under a vault list and on the lock screen: where the offline vault is now. With a copy in iCloud that is
    /// old, or will be because the backup is off or failing, it claims neither "only" nor "backed up".
    @MainActor static func placeNow(_ engine: BackupEngine) -> String {
        switch (engine.inCloud, engine.status) {
        case (.nothing, _), (.waiting, _): return String(localized: "On this \(BBDevice.word) only")
        case (.current, .on), (.current, .running): return String(localized: "On this \(BBDevice.word), backed up to iCloud")
        default: return String(localized: "On this \(BBDevice.word)")
        }
    }

    static func outdated(_ date: Date) -> String {
        from(date) + " " + String(localized: "Newer changes are not in it.")
    }

    static func from(_ date: Date) -> String {
        let time = date.formatted(date: .omitted, time: .shortened)
        let when = Calendar.current.isDateInToday(date) ? String(localized: "today, \(time)", comment: "Inside a sentence: the backup is from today, 09:32")
                                                        : BackupText.when(date)
        return String(localized: "The backup in iCloud is from \(when).")
    }
    static var waiting: String { String(localized: "Its backup hasn't reached iCloud yet, so don't count on it.") }
    static var tooLarge: String { String(localized: "This vault is too large for a backup.") }
}
