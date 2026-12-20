import SwiftUI
import UIKit

/// pass-ios-launch 125: the digits of a sign-in code, from whatever was typed, pasted or filled in.
enum CodeEntry {
    /// ASCII digits only, at most `length`: "123 456", "123-456" and "Your code: 123456" all give "123456".
    nonisolated static func clean(_ s: String, length: Int) -> String {
        String(s.filter { $0.isASCII && $0.isNumber }.prefix(length))
    }

    /// The delete-account code field takes a six-digit code or an eight-digit backup code: a value that is all digits once
    /// spaces and dashes are gone gets those digits; anything else is left as typed (nil).
    nonisolated static func compact(_ s: String) -> String? {
        let d = s.filter { !$0.isWhitespace && $0 != "-" }
        return !d.isEmpty && d.allSatisfy({ $0.isASCII && $0.isNumber }) ? d : nil
    }
}

/// The six digit boxes of a two-step code (PI-A26). One real UITextField lies over the boxes (clear text, clear caret),
/// so a tap focuses it, a hold opens iOS's own edit menu with Paste, and the keyboard offers the code AutoFill
/// (.oneTimeCode). Typed, pasted and filled-in text is cleaned to digits; a full code calls `onComplete` once.
/// Before 125 the field was a 0.02-opacity one-line SwiftUI TextField under the boxes and the boxes' tap gesture took the
/// touches, so the hold that opens the Paste menu never reached it.
struct CodeBoxes: View {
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

    var body: some View {
        // A compact centred row of fixed-size cells; the field lies over the row only, so the next line sits tight under it.
        // Paste: hold on the row (iOS's edit menu), the keyboard's code AutoFill, or the system paste; no separate button.
        HStack(spacing: Space.sm) {
            ForEach(0..<length, id: \.self) { i in
                let chars = Array(code)
                let current = i == chars.count && (focused || showFocus)
                ZStack {
                    RoundedRectangle(cornerRadius: Radius.xl).fill(t.field)
                    RoundedRectangle(cornerRadius: Radius.xl)
                        .stroke(failed ? t.red : (current ? t.accent : t.cardBorder), lineWidth: failed || current ? 2 : 0.5)
                    if i < chars.count { Text(String(chars[i])).font(.system(.title2, design: .monospaced).weight(.medium)) }
                }.frame(width: width, height: height)
            }
        }
        .fixedSize()
        .accessibilityHidden(true)   // the field over the boxes carries the label and the value
        .overlay {
            CodeInput(code: $code, focused: $focused, length: length, id: id, autoFocus: autoFocus, board: board,
                      label: String(localized: "Code"), onComplete: onComplete)
        }
        .frame(maxWidth: .infinity)
    }
}

/// The UITextField behind `CodeBoxes`. Paste is the only edit-menu action; it reads `board` (the general pasteboard in
/// the app, a named one in the tests).
final class CodeTextField: UITextField {
    var board: UIPasteboard = .general
    var onPaste: ((String) -> Void)?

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
    let onComplete: (String) -> Void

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
        f.text = code
        f.board = board
        f.accessibilityIdentifier = id
        f.accessibilityLabel = label
        f.setContentHuggingPriority(.defaultLow, for: .horizontal)
        f.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        f.setContentHuggingPriority(.defaultLow, for: .vertical)
        f.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        let c = context.coordinator
        f.addTarget(c, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
        f.addTarget(c, action: #selector(Coordinator.began), for: .editingDidBegin)
        f.addTarget(c, action: #selector(Coordinator.ended), for: .editingDidEnd)
        f.onPaste = { [weak f, weak c] s in if let f, let c { c.paste(s, into: f) } }
        if autoFocus { DispatchQueue.main.async { [weak f] in f?.becomeFirstResponder() } }
        return f
    }

    /// As large as the boxes, so a tap or a hold anywhere on them reaches the field.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: CodeTextField, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions()
    }

    func updateUIView(_ f: CodeTextField, context: Context) {
        context.coordinator.parent = self
        f.board = board
        if f.text != code {
            f.text = code
            if code.count < length { context.coordinator.submitted = nil }
        }
    }

    final class Coordinator: NSObject {
        var parent: CodeInput
        /// The full code last handed to `onComplete`, so one code is submitted once however many edits report it.
        var submitted: String?
        init(_ parent: CodeInput) { self.parent = parent }

        /// Typing, the keyboard's code AutoFill and the system's own paste all end here.
        @objc func changed(_ f: UITextField) { set(CodeEntry.clean(f.text ?? "", length: parent.length), on: f) }
        @objc func began() { parent.focused = true }
        @objc func ended() { parent.focused = false }

        /// A pasted full code replaces what is there; a part of one is added after it.
        func paste(_ s: String, into f: UITextField) {
            let p = CodeEntry.clean(s, length: parent.length)
            guard !p.isEmpty else { return }
            set(p.count == parent.length ? p : CodeEntry.clean((f.text ?? "") + p, length: parent.length), on: f)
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
