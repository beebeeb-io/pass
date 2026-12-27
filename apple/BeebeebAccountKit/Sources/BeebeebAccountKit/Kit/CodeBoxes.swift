import SwiftUI
import UIKit

/// pass-ios-launch 125: the digits of a sign-in code, from whatever was typed, pasted or filled in.
public enum CodeEntry {
    /// ASCII digits only: "123 456", "123-456" and "Your code: 123456" all give "123456". Never cut: a longer number is no code.
    nonisolated static func clean(_ s: String) -> String { s.filter { $0.isASCII && $0.isNumber } }

    /// The code in a text: its first group of exactly `length` digits, spaces and dashes inside allowed. A longer number is
    /// another code (a backup code, say), never the start of this one.
    nonisolated static func full(_ s: String, length: Int) -> String? {
        s.split { !($0.isASCII && $0.isNumber) && $0 != "-" && ($0.isNewline || !$0.isWhitespace) }
            .map { clean(String($0)) }.first { $0.count == length }
    }

    enum Edit: Equatable { case take, replace(String), refuse }

    /// What to do with `new` going into `range` of `text`: take it while the digits fit; past the length only a full code
    /// counts, and it replaces what is there. Anything else would make a code nobody typed.
    nonisolated static func edit(_ text: String, _ range: NSRange, _ new: String, length: Int) -> Edit {
        // Undo after the field was emptied can name a range that is no longer there, and that would crash below.
        guard NSMaxRange(range) <= (text as NSString).length else { return .refuse }
        let after = (text as NSString).replacingCharacters(in: range, with: new)
        if clean(after).count <= length { return .take }
        return full(new, length: length).map(Edit.replace) ?? .refuse
    }

    /// The delete-account code field takes a six-digit code or an eight-digit backup code: a value that is all digits once
    /// spaces and dashes are gone gets those digits; anything else is left as typed (nil).
    public nonisolated static func compact(_ s: String) -> String? {
        let d = s.filter { !$0.isWhitespace && $0 != "-" }
        return !d.isEmpty && d.allSatisfy({ $0.isASCII && $0.isNumber }) ? d : nil
    }
}

/// The six digit boxes of a two-step code (PI-A26). One real UITextField lies over the boxes (clear text, clear caret),
/// so a tap focuses it, a hold opens iOS's own edit menu with Paste, and the keyboard offers the code AutoFill
/// (.oneTimeCode). Typed, pasted and filled-in text is cleaned to digits; a full code calls `onComplete` once,
/// and pasting it again is a new try.
/// Before 125 the field was a 0.02-opacity one-line SwiftUI TextField under the boxes and the boxes' tap gesture took the
/// touches, so the hold that opens the Paste menu never reached it.
public struct CodeBoxes: View {
    @Binding var code: String
    var length = 6
    var failed = false
    var id = "code"
    var autoFocus = true
    var board: UIPasteboard = .general
    /// Draws the focus ring on the next empty cell without a keyboard (the snapshot test); the app leaves it false.
    var showFocus = false
    let onComplete: (String) -> Void

    @Environment(\.theme) private var t
    @State private var focused = false
    @ScaledMetric(relativeTo: .title2) private var height: CGFloat = 52
    @ScaledMetric(relativeTo: .title2) private var width: CGFloat = 44

    /// Put `AccountKitThemed` around it: the colours are the package's own.
    public init(code: Binding<String>, length: Int = 6, failed: Bool = false, id: String = "code", autoFocus: Bool = true,
                board: UIPasteboard = .general, onComplete: @escaping (String) -> Void) {
        self.init(code: code, length: length, failed: failed, id: id, autoFocus: autoFocus, board: board, showFocus: false, onComplete: onComplete)
    }

    init(code: Binding<String>, length: Int = 6, failed: Bool = false, id: String = "code", autoFocus: Bool = true,
         board: UIPasteboard = .general, showFocus: Bool, onComplete: @escaping (String) -> Void) {
        _code = code; self.length = length; self.failed = failed; self.id = id; self.autoFocus = autoFocus
        self.board = board; self.showFocus = showFocus; self.onComplete = onComplete
    }

    public var body: some View {
        // A compact centred row; the cells get narrower where large text would push them off the screen.
        // The field lies over the row only, so the next line sits tight under it.
        // Paste: hold on the row (iOS's edit menu), the keyboard's code AutoFill, or the system paste; no separate button.
        HStack(spacing: Space.sm) {
            ForEach(0..<length, id: \.self) { i in
                let chars = Array(code)
                let current = !failed && i == chars.count && (focused || showFocus)
                ZStack {
                    RoundedRectangle(cornerRadius: Radius.box).fill(current ? t.card : t.field)
                    RoundedRectangle(cornerRadius: Radius.box)
                        .strokeBorder(failed ? t.red : (current ? t.accentDeep : t.cardBorder), lineWidth: failed ? 1.5 : current ? 1 : 0.5)
                    // The 3 pt amber ring lies outside the box.
                    if current { RoundedRectangle(cornerRadius: Radius.box + 1.5).stroke(t.accent.opacity(0.4), lineWidth: 3).padding(-1.5) }
                    if i < chars.count { Text(String(chars[i])).font(.system(.title2, design: .monospaced).weight(.semibold)) }
                }.frame(maxWidth: width).frame(height: height)
            }
        }
        .accessibilityHidden(true)   // the field over the boxes carries the label and the value
        .overlay {
            CodeInput(code: $code, focused: $focused, length: length, id: id, autoFocus: autoFocus, board: board,
                      label: String(localized: "Code"), onComplete: onComplete)
        }
        .frame(maxWidth: .infinity)
    }
}

/// pass-ios-launch 162: the one field of the sign-up code (PI-L03): eight boxes are wider than the page. The same
/// UITextField as behind `CodeBoxes`, with its text and caret drawn; the caller draws the box around it. The field covers
/// the whole box (the text is inset), so a tap or a hold anywhere in it reaches the field.
struct CodeField: View {
    @Binding var code: String
    @Binding var focused: Bool
    let length: Int
    var id = "code"
    var autoFocus = true
    var board: UIPasteboard = .general
    let onComplete: (String) -> Void

    @Environment(\.theme) private var t

    var body: some View {
        CodeInput(code: $code, focused: $focused, length: length, id: id, autoFocus: autoFocus, board: board,
                  label: String(localized: "Code"), shown: .init(text: t.text, caret: t.accentDeep, inset: 13),
                  onComplete: onComplete)
    }
}

/// The UITextField behind `CodeBoxes` and `CodeField`. Paste is the only edit-menu action; it reads `board` (the general
/// pasteboard in the app, a named one in the tests).
final class CodeTextField: UITextField {
    var board: UIPasteboard = .general
    var onPaste: ((String) -> Void)?
    var inset: CGFloat = 0

    override func textRect(forBounds bounds: CGRect) -> CGRect { super.textRect(forBounds: bounds).insetBy(dx: inset, dy: 0) }
    override func editingRect(forBounds bounds: CGRect) -> CGRect { super.editingRect(forBounds: bounds).insetBy(dx: inset, dy: 0) }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        action == #selector(paste(_:)) ? board.hasStrings : false
    }

    override func paste(_ sender: Any?) { onPaste?(board.string ?? "") }
}

private struct CodeInput: UIViewRepresentable {
    @Binding var code: String
    @Binding var focused: Bool
    let length: Int
    let id: String
    let autoFocus: Bool
    let board: UIPasteboard
    let label: String
    /// Set when the field itself is what the person sees (`CodeField`); nil under the boxes, where it stays clear.
    var shown: Shown?
    let onComplete: (String) -> Void

    struct Shown { let text: Color; let caret: Color; let inset: CGFloat }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> CodeTextField {
        let f = CodeTextField()
        f.keyboardType = .numberPad
        f.textContentType = .oneTimeCode
        f.autocorrectionType = .no
        f.spellCheckingType = .no
        f.smartInsertDeleteType = .no
        f.textColor = .clear
        f.tintColor = .clear
        f.backgroundColor = .clear
        f.borderStyle = .none
        f.font = .monospacedDigitSystemFont(ofSize: UIFont.preferredFont(forTextStyle: .title2).pointSize, weight: .medium)
        if let shown {
            f.inset = shown.inset
            f.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: .monospacedSystemFont(ofSize: 15.5, weight: .regular))
            f.adjustsFontForContentSizeCategory = true
            paint(f, shown)
        }
        f.text = code
        f.board = board
        f.delegate = context.coordinator
        f.accessibilityIdentifier = id
        f.accessibilityLabel = label
        f.setContentHuggingPriority(.defaultLow, for: .horizontal)
        f.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        f.setContentHuggingPriority(.defaultLow, for: .vertical)
        f.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        let c = context.coordinator
        // A full code already here (the person came back to this step) was handed over before: an edit that leaves it
        // unchanged, such as a ninth digit, does not send it again.
        c.submitted = code.count == length ? code : nil
        f.addTarget(c, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
        f.addTarget(c, action: #selector(Coordinator.began), for: .editingDidBegin)
        f.addTarget(c, action: #selector(Coordinator.ended), for: .editingDidEnd)
        f.onPaste = { [weak f, weak c] s in if let f, let c { c.paste(s, into: f) } }
        if autoFocus { DispatchQueue.main.async { [weak f] in f?.becomeFirstResponder() } }
        return f
    }

    /// As large as the boxes, so a tap or a hold anywhere on them reaches the field. Shown on its own it is as high as a
    /// form field (44 pt), and grows with large text.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: CodeTextField, context: Context) -> CGSize? {
        var size = proposal.replacingUnspecifiedDimensions()
        if shown != nil { size.height = max(44, ceil(uiView.font?.lineHeight ?? 0) + 2 * Space.md) }
        return size
    }

    private func paint(_ f: CodeTextField, _ s: Shown) {
        f.textColor = UIColor(s.text)
        f.tintColor = UIColor(s.caret)
    }

    func updateUIView(_ f: CodeTextField, context: Context) {
        context.coordinator.parent = self
        f.board = board
        if let shown { paint(f, shown) }
        if f.text != code {
            f.text = code
            if code.count < length { context.coordinator.submitted = nil }
        }
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: CodeInput
        /// The full code last handed to `onComplete`, so one code is submitted once however many edits report it.
        /// A paste clears it: the person asks for that code again (after being offline, say).
        var submitted: String?
        init(_ parent: CodeInput) { self.parent = parent }

        /// Typing, the keyboard's code AutoFill and the system's own paste all end here.
        /// More digits than the code has: only a full code in it counts, else what was there comes back.
        @objc func changed(_ f: UITextField) {
            let s = f.text ?? "", c = CodeEntry.clean(s)
            set(c.count <= parent.length ? c : CodeEntry.full(s, length: parent.length) ?? parent.code, on: f)
        }
        @objc func began() { parent.focused = true }
        @objc func ended() { parent.focused = false }

        func textField(_ f: UITextField, shouldChangeCharactersIn range: NSRange, replacementString s: String) -> Bool {
            switch CodeEntry.edit(f.text ?? "", range, s, length: parent.length) {
            case .take: return true
            case .replace(let c): set(c, on: f); return false
            case .refuse: return false
            }
        }

        /// A pasted full code replaces what is there. A part of one goes in at the caret or over the selection when the
        /// person can see them (`CodeField`), and after what is there under the boxes; one that does not fit is refused.
        func paste(_ s: String, into f: UITextField) {
            if let c = CodeEntry.full(s, length: parent.length) { submitted = nil; return set(c, on: f) }
            let p = CodeEntry.clean(s)
            guard !p.isEmpty else { return }
            let end = f.textRange(from: f.endOfDocument, to: f.endOfDocument)
            guard let r = (parent.shown != nil ? f.selectedTextRange : nil) ?? end else { return }
            let at = NSRange(location: f.offset(from: f.beginningOfDocument, to: r.start), length: f.offset(from: r.start, to: r.end))
            guard CodeEntry.edit(f.text ?? "", at, p, length: parent.length) == .take else { return }
            f.replace(r, withText: p)
            set(CodeEntry.clean(f.text ?? ""), on: f)
        }

        private func set(_ c: String, on f: UITextField) {
            if f.text != c { f.text = c }
            if parent.code != c { parent.code = c }
            guard c.count == parent.length else { submitted = nil; return }
            guard submitted != c else { return }
            submitted = c
            parent.onComplete(c)
        }
    }
}
