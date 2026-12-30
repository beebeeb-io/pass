import BeebeebWide
import SwiftUI
import UIKit

/// A shortcut without a button on the page: the system lists it when ⌘ is held.
struct KeyButton: View {
    private let name: LocalizedStringKey
    private let key: KeyEquivalent
    private let modifiers: EventModifiers
    private let action: () -> Void

    init(_ name: LocalizedStringKey, _ key: KeyEquivalent, _ modifiers: EventModifiers = .command, action: @escaping () -> Void) {
        self.name = name; self.key = key; self.modifiers = modifiers; self.action = action
    }

    var body: some View {
        Button(name) { if PassKeys.isFree { action() } }
            .keyboardShortcut(key, modifiers: modifiers)
            .opacity(0).frame(width: 0, height: 0)
            .allowsHitTesting(false).accessibilityHidden(true)
    }
}

/// ⌘S for the button of a page that is no sheet: only while the page is on screen, nothing lies over it and the button can be pressed.
struct SaveKey: ViewModifier {
    @Environment(\.isEnabled) private var isEnabled
    @State private var onScreen = false
    let name: LocalizedStringKey
    let action: () -> Void

    func body(content: Content) -> some View {
        content
            .background { if onScreen, isEnabled { KeyButton(name, "s", action: action) } }
            .onAppear { onScreen = true }.onDisappear { onScreen = false }
    }
}

/// The shortcuts of the whole app. Those of a page stand in the page.
struct PassKeys: View {
    @ObservedObject var router: PassRouter
    @EnvironmentObject private var app: AppModel
    @ObservedObject private var index = VaultIndex.shared
    @Environment(\.bbWidth) private var width

    var body: some View {
        if app.stage == .unlocked {
            ZStack {
                KeyButton("Home", "1") { router.tab = .home }
                KeyButton("Vaults", "2") { router.tab = .vaults }
                KeyButton("Health", "3") { router.tab = .health }
                KeyButton("Search", "4") { router.search(besidePage: width == .side) }
                KeyButton("Search", "k") { router.search(besidePage: width == .side) }
                KeyButton("Search", "f") { router.search(besidePage: width == .side) }
                KeyButton("Lock now", "l", [.command, .shift]) { app.lock() }
                if app.mayWrite {
                    KeyButton("New login", "n") { new(.login) }
                    KeyButton("New secure note", "n", [.command, .shift]) { new(.note) }
                    KeyButton("New server", "n", [.command, .option]) { new(.server) }
                }
            }
        }
    }

    /// Into the vault that is shown or picked, else one of their own. Without any the sheet with the kinds says why.
    private func new(_ kind: NewKind) {
        var into: String?
        if router.tab == .vaults { into = router.shownVault }
        else if router.tab != .health, case .vault(let id) = index.listedScope { into = id }
        if let id = into, index.vaults.first(where: { $0.id == id })?.canWrite != true { into = nil }
        if let vault = into ?? app.ownVaultId { router.sheet = .new(kind, vault: vault) } else { router.sheet = .newItem(vault: nil, ground: false) }
    }

    /// A question of our own lies over the page, which UIKit does not know as presented.
    static var asking = false

    /// Nothing lies over the window: no sheet, no question. A search field that is open is not over it.
    static var isFree: Bool {
        if asking { return false }
        for w in UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).flatMap(\.windows) where !w.isHidden {
            var all = [w.rootViewController].compactMap { $0 }
            while let c = all.popLast() {
                if let over = c.presentedViewController, !(over is UISearchController), !over.isBeingDismissed { return false }
                all += c.children
            }
        }
        return true
    }

    /// Somebody types: ⌘⌫ empties the line there.
    static var isTyping: Bool {
        FirstResponder.found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.passFindFirst), to: nil, from: nil, for: nil)
        return FirstResponder.found is UITextInput
    }
}

@MainActor private enum FirstResponder { static weak var found: UIResponder? }
private extension UIResponder {
    @objc func passFindFirst() { FirstResponder.found = self }
}

/// ↓ and ↑ open the next and the previous of a list that has its page beside it.
struct ListSteps: ViewModifier {
    @Environment(\.openPage) private var action
    @Environment(\.bbWidth) private var width
    @State private var onScreen = false
    let pages: () -> [OpenPage]
    let scroll: (OpenPage) -> Void

    func body(content: Content) -> some View {
        content.background {
            if onScreen, width == .side, action != nil {
                KeyButton("Next", .downArrow, []) { step(1) }
                KeyButton("Previous", .upArrow, []) { step(-1) }
            }
        }
        .onAppear { onScreen = true }.onDisappear { onScreen = false }
    }

    private func step(_ by: Int) {
        guard let action, !PassKeys.isTyping else { return }
        let all = pages()
        let next = all.firstIndex { action.isOpen($0.id) }.map { $0 + by } ?? 0
        guard all.indices.contains(next) else { return }
        action.open(all[next])
        scroll(all[next])
    }
}
