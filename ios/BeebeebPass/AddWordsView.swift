import SwiftUI
import UIKit

/// The outcome of sending the 12 words to the session's `ensureKeyEntry`, off the main actor.
private enum AddWordsOutcome: Sendable {
    case saved
    case mismatch   // MasterKeyMismatch: the words are not this vault's (or account's) master key
    case travel     // travel mode is on in the account
    case plan       // the account's plan has no Pass right now; nothing was written
    case offline    // Beebeeb could not be reached; the words were not checked
    case other      // anything else, also no vault to write into
}

/// The sheet of PI-L20..PI-L20d: twelve boxes, Cancel and Add. The words are proved against the open key by the crate's
/// `ensureKeyEntry` before anything is written; a miss keeps the boxes filled and says why. Leaving, locking or the
/// background empties the boxes.
struct AddWordsSheet: View {
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    /// Called after the words are saved, before the sheet closes (Settings' master key sheet closes with it).
    var onAdded: (() -> Void)? = nil

    init(onAdded: (() -> Void)? = nil) { self.onAdded = onAdded }
    @State private var words = Array(repeating: "", count: 12)
    @FocusState private var wordFocus: Int?
    @State private var mismatch = false
    @State private var notice: Notice?
    @State private var working = false
    @State private var column: CGFloat = 0
    @State private var bars: CGFloat = 0

    /// A neutral notice: bold first line, second line when there is one.
    private struct Notice: Equatable {
        enum Kind: Equatable { case travel, plan, offline, other }
        let kind: Kind
        var title: String { kind == .travel ? String(localized: "Turn off travel mode first.")
            : String(localized: "Your words were not saved.") }
        var text: String? {
            switch kind {
            case .travel: return nil
            case .plan: return String(localized: "Pass isn't part of your plan right now.")
            case .offline: return String(localized: "Check your connection and try again.")
            case .other: return String(localized: "Try again.")
            }
        }
        var icon: String { kind == .offline ? "icloud.slash" : "info.circle" }
        var id: String {
            switch kind {
            case .travel: return "add-words-travel"
            case .plan: return "add-words-plan"
            case .offline: return "add-words-offline"
            case .other: return "add-words-failed"
            }
        }
    }

    private var complete: Bool { words.allSatisfy { !$0.isEmpty } }

    /// One word per box; a paste of several fills the boxes after it (as the 12 words of Open a backup).
    private func spread(_ i: Int, _ v: String) {
        guard !working else { return }
        if mismatch || notice != nil { mismatch = false; notice = nil }
        let parts = v.lowercased().split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "," }).map(String.init)
        if parts.count == 1, v.last?.isWhitespace == true, i < 11 { words[i] = parts[0]; wordFocus = i + 1; return }
        guard parts.count > 1 else { words[i] = v.lowercased().filter { !$0.isWhitespace }; return }
        for (k, p) in parts.enumerated() where i + k < 12 { words[i + k] = p }
        wordFocus = min(i + parts.count, 11)
    }

    /// After a miss, only a word that is not in the word list is marked. Never in the no-network state.
    private func unknownWord(_ i: Int) -> Bool {
        guard mismatch else { return false }
        let w = words[i]
        return !localWordSuggestions(prefix: w, limit: 8).contains(w)
    }

    private func box(_ i: Int) -> some View {
        let focused = wordFocus == i, bad = unknownWord(i)
        return HStack(spacing: 8) {
            Text(verbatim: "\(i + 1)").font(.system(.caption, design: .monospaced)).foregroundStyle(t.textTertiary)
                .fixedSize().frame(minWidth: 18, alignment: .trailing)
            TextField("", text: Binding(get: { words[i] }, set: { spread(i, $0) }))
                .font(.system(.footnote, design: .monospaced)).textInputAutocapitalization(.never).autocorrectionDisabled()
                .submitLabel(i == 11 ? .go : .next).focused($wordFocus, equals: i)
                .onSubmit { if i < 11 { wordFocus = i + 1 } else { submit() } }
                .disabled(working)
                .accessibilityLabel(Text("Word \(i + 1)"))
                .accessibilityIdentifier("add-word-\(i + 1)")
        }
        .padding(.horizontal, 10).frame(minHeight: 38)
        .background(focused ? t.card : t.field, in: RoundedRectangle(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).stroke(bad ? t.errorOutline : focused ? t.accentDeep : t.cardBorder,
                                                                    lineWidth: bad || focused ? 1.5 : 0.5))
    }

    private var wordGrid: some View {
        Group {
            if typeSize.isAccessibilitySize {
                VStack(spacing: 8) { ForEach(0..<12, id: \.self) { i in box(i) } }
            } else {
                VStack(spacing: 8) {
                    ForEach(0..<4, id: \.self) { r in
                        HStack(spacing: 8) { ForEach(0..<3, id: \.self) { c in box(r * 3 + c) } }
                    }
                }
            }
        }
        .accessibilityIdentifier("add-words-boxes")
    }

    /// Red card when the words do not belong to this vault (PI-L20c).
    private var mismatchCard: some View {
        let offline = app.localUnlocked
        return HStack(alignment: .top, spacing: 12) {
            Image(systemName: "info.circle").foregroundStyle(t.red).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(offline ? "These 12 words don't belong to this vault." : "These 12 words don't belong to this account.")
                    .font(.callout.weight(.semibold))
                Text("Check them against what you wrote down.").font(.callout).foregroundStyle(t.textSecondary)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.red.opacity(0.14), in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier("add-words-mismatch")
    }

    /// Neutral notice: travel mode or the plan (info icon), no network (cloud-off), or any other failure (PI-L20d).
    private func noticeCard(_ n: Notice) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: n.icon).foregroundStyle(t.textSecondary).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(n.title).font(.callout.weight(.semibold)).foregroundStyle(t.text)
                if let text = n.text { Text(text).font(.callout).foregroundStyle(t.textSecondary) }
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(t.tile, in: RoundedRectangle(cornerRadius: Radius.xl))
        .accessibilityElement(children: .combine).accessibilityIdentifier(n.id)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Type the words you wrote down. Pass keeps them in this entry, so you can look at them later.")
                        .font(.subheadline).foregroundStyle(t.textSecondary).fixedSize(horizontal: false, vertical: true)
                    if mismatch { mismatchCard }
                    else if let notice { noticeCard(notice) }
                    wordGrid
                    PrimaryButton(title: String(localized: "Add"), busy: working, id: "add-words-add") { submit() }
                        .disabled(!complete || working)
                        .padding(.top, 4)
                }
                .padding(.horizontal, 20).padding(.top, 8).padding(.bottom, 5)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { column = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { bars = $0 }
            .ignoresSafeArea(.container, edges: .bottom)
            .navigationTitle("Add your 12 words").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { clearBoxes(); dismiss() }.keyboardShortcut(.cancelAction).accessibilityIdentifier("add-words-cancel")
            } }
        }
        .bbSheet(t)
        .presentationDetents(detents)
        .presentationDragIndicator(.visible)
        .remaskOnBackground { clearBoxes() }
        .onDisappear { clearBoxes() }
        .onChange(of: app.stage) { _, s in if s != .unlocked { clearBoxes() } }
        .onChange(of: app.localUnlocked) { _, _ in clearBoxes() }
        .task {
            // PI-L20: the first box has the focus when the sheet opens.
            try? await Task.sleep(nanoseconds: 250_000_000)
            if wordFocus == nil && !working && words.allSatisfy({ $0.isEmpty }) { wordFocus = 0 }
        }
    }

    /// As tall as the content at the standard sizes; the large size scrolls when the boxes go in one column.
    private var detents: Set<PresentationDetent> {
        typeSize.isAccessibilitySize ? [.large] : [column > 0 ? .height(column + bars) : .medium]
    }

    private func clearBoxes() {
        words = Array(repeating: "", count: 12)
        mismatch = false; notice = nil
    }

    private func announce(_ text: String) {
        UIAccessibility.post(notification: .announcement, argument: text)
    }

    private nonisolated static func classify(_ e: Error) -> AddWordsOutcome {
        if case PassFfiError.MasterKeyMismatch = e { return .mismatch }
        let raw: String
        if case PassFfiError.Failed(let m) = e { raw = m }
        else if case FetchError.Network(let m) = e { raw = "network: " + m }
        else { raw = "\(e)" }
        let r = raw.lowercased()
        if r.contains("travel_mode") { return .travel }
        if AppModel.refusedByPlan(r) { return .plan }
        if r.contains("network") || r.contains("offline") || r.contains("internet") || r.contains("connect") || r.contains("timed out") { return .offline }
        return .other
    }

    private func submit() {
        guard complete, !working else { return }
        wordFocus = nil
        mismatch = false; notice = nil
        working = true
        let phrase = words.joined(separator: " ").lowercased()
        let s = app.session
        let local = app.localUnlocked
        Task {
            // The session's own call, off the main actor: the crate proves the words against the open key before it writes.
            let outcome: AddWordsOutcome = await Task.detached(priority: .userInitiated) {
                do { _ = try s.ensureKeyEntry(words: phrase, accountPassword: nil); return .saved }
                catch { return Self.classify(error) }
            }.value
            working = false
            guard app.session === s, app.stage == .unlocked, app.localUnlocked == local else { clearBoxes(); return }
            switch outcome {
            case .saved:
                clearBoxes()
                await app.loadItems()   // the entry shows the words masked
                onAdded?()
                dismiss()
            case .mismatch:
                mismatch = true
                announce(local ? String(localized: "These 12 words don't belong to this vault. Check them against what you wrote down.")
                               : String(localized: "These 12 words don't belong to this account. Check them against what you wrote down."))
            case .travel:
                let n = Notice(kind: .travel); notice = n; announce(n.title)
            case .plan:
                let n = Notice(kind: .plan); notice = n
                announce(String(localized: "Your words were not saved. Pass isn't part of your plan right now."))
            case .offline:
                let n = Notice(kind: .offline); notice = n
                announce(String(localized: "Your words were not saved. Check your connection and try again."))
            case .other:
                let n = Notice(kind: .other); notice = n
                announce(String(localized: "Your words were not saved. Try again."))
            }
        }
    }
}
