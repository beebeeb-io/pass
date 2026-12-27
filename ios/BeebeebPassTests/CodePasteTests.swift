import SwiftUI
import UIKit
import XCTest
@testable import BeebeebAccountKit

/// pass-ios-launch 125: the two-step code boxes take a paste. The boxes are hosted in a window and "123 456" goes through
/// the field's own Paste action (the one iOS's hold menu sends), then through the keyboard's code AutoFill path.
@MainActor
final class CodePasteTests: XCTestCase {
    private final class Box { var code = ""; var submitted: [String] = [] }

    func testCleanKeepsTheDigitsOfAPastedCode() {
        XCTAssertEqual(CodeEntry.full("123 456", length: 6), "123456")
        XCTAssertEqual(CodeEntry.full("123-456", length: 6), "123456")
        XCTAssertEqual(CodeEntry.full(" 123456\n", length: 6), "123456")
        XCTAssertEqual(CodeEntry.full("Your code: 123 456", length: 6), "123456")
        XCTAssertEqual(CodeEntry.full("1234 5678", length: 8), "12345678")
        XCTAssertNil(CodeEntry.full("1234567", length: 6), "a longer number is another code, never the start of this one")
        XCTAssertNil(CodeEntry.full("1234 5678", length: 6))
        XCTAssertEqual(CodeEntry.clean("１２３"), "", "only ASCII digits go to the server")
        XCTAssertEqual(CodeEntry.clean("abc"), "")
    }

    func testDeleteCodeCompactsOnlyAllDigitValues() {
        XCTAssertEqual(CodeEntry.compact("123 456"), "123456")
        XCTAssertEqual(CodeEntry.compact("123-456"), "123456")
        XCTAssertEqual(CodeEntry.compact("1234 5678"), "12345678", "an eight-digit backup code keeps all its digits")
        XCTAssertNil(CodeEntry.compact("abcd-efgh"), "anything else is left as typed")
        XCTAssertNil(CodeEntry.compact(" - "))
    }

    func testPastedSpacedCodeFillsTheBoxesAndSubmitsOnce() throws {
        let board = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: board.name) }
        let box = Box()
        let binding = Binding(get: { box.code }, set: { box.code = $0 })
        let host = UIHostingController(rootView: CodeBoxes(code: binding, autoFocus: false, board: board) { box.submitted.append($0) })
        let window = try XCTUnwrap(Self.window())
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let field = try XCTUnwrap(Self.field(in: host.view))

        XCTAssertEqual(field.textContentType, .oneTimeCode)
        XCTAssertEqual(field.keyboardType, .numberPad)
        XCTAssertEqual(field.accessibilityIdentifier, "code")
        XCTAssertGreaterThanOrEqual(field.bounds.height, 44, "the field covers the boxes, so a hold on them reaches it")

        let paste = #selector(UIResponderStandardEditActions.paste(_:))
        XCTAssertFalse(field.canPerformAction(paste, withSender: nil), "an empty pasteboard offers no Paste")
        board.string = "123 456"
        XCTAssertTrue(field.canPerformAction(paste, withSender: nil))
        XCTAssertFalse(field.canPerformAction(#selector(UIResponderStandardEditActions.selectAll(_:)), withSender: nil))

        field.paste(nil)
        XCTAssertEqual(field.text, "123456")
        XCTAssertEqual(box.code, "123456")
        XCTAssertEqual(box.submitted, ["123456"], "the pasted code is submitted at once, and once")

        // The keyboard's code AutoFill inserts the text and reports an edit: the same code is not sent twice.
        field.text = "123 456"
        field.sendActions(for: .editingChanged)
        XCTAssertEqual(field.text, "123456")
        XCTAssertEqual(box.submitted, ["123456"])

        // A new code after a wrong one: cleared, then filled in with a dash.
        field.text = ""
        field.sendActions(for: .editingChanged)
        field.text = "654-321"
        field.sendActions(for: .editingChanged)
        XCTAssertEqual(box.code, "654321")
        XCTAssertEqual(box.submitted, ["123456", "654321"])

        // Part of a code is added after the digits already typed; one that does not fit changes nothing.
        field.text = "12"
        field.sendActions(for: .editingChanged)
        board.string = "34 5"
        field.paste(nil)
        XCTAssertEqual(box.code, "12345")
        board.string = "6789"
        field.paste(nil)
        XCTAssertEqual(box.code, "12345")
        board.string = "6"
        field.paste(nil)
        XCTAssertEqual(box.code, "123456")
        XCTAssertEqual(box.submitted, ["123456", "654321", "123456"])

        // A longer number, pasted or filled in, is not cut to six digits and sends nothing.
        board.string = "7654321"
        field.paste(nil)
        XCTAssertEqual(box.code, "123456")
        field.text = "7654321"
        field.sendActions(for: .editingChanged)
        XCTAssertEqual(field.text, "123456")
        XCTAssertEqual(box.submitted, ["123456", "654321", "123456"])

        board.string = "no digits"
        field.paste(nil)
        XCTAssertEqual(box.code, "123456", "a paste without digits changes nothing")
    }

    private static func window() -> UIWindow? {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { return nil }
        let w = UIWindow(windowScene: scene)
        w.frame = CGRect(x: 0, y: 0, width: 390, height: 400)
        return w
    }

    /// The hosting view makes the representable on its first layout; spin the run loop until it is there.
    private static func field(in view: UIView) -> CodeTextField? {
        for _ in 0..<40 {
            view.setNeedsLayout()
            view.layoutIfNeeded()
            if let f = find(view), f.bounds.width > 0 { return f }
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }
        return nil
    }

    private static func find(_ v: UIView) -> CodeTextField? {
        if let f = v as? CodeTextField { return f }
        for s in v.subviews { if let f = find(s) { return f } }
        return nil
    }
}
