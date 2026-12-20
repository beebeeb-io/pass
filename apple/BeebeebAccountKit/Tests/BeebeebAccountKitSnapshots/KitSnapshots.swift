import SwiftUI
import XCTest
@testable import BeebeebAccountKit

@MainActor
final class KitSnapshots: XCTestCase {
    func testAmberButton() {
        snap(VStack { AmberButton(title: "Try 14 days free", sub: "then € 46,99 per year", id: "x") {} }.padding(20), name: "kit-amber")
    }
}
