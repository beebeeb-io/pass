import SwiftUI
import XCTest
@testable import BeebeebAccountKit

/// CodeBoxes with the next empty cell focused (amber ring), light and dark; compare with frame-second-factor.
@MainActor
final class CodeBoxesSnapshots: XCTestCase {
    private struct Host: View {
        @State var code = "4820"
        var body: some View {
            VStack(alignment: .leading, spacing: Space.md) {
                Text("Two-factor authentication").font(.largeTitle.bold())
                CodeBoxes(code: $code, autoFocus: false, showFocus: true, onComplete: { _ in })
                Text("The code is checked as soon as you type the sixth digit.").font(.caption)
            }.padding(.horizontal, 21).padding(.top, 59 + 120).frame(maxHeight: .infinity, alignment: .top)
        }
    }

    func testCodeBoxesFocused() {
        snap(Host(), name: "codeboxes-focused")
    }
}
