import SwiftUI
import XCTest
@testable import BeebeebAccountKit

@MainActor
final class KitSnapshots: XCTestCase {
    func testAmberButton() {
        snap(VStack { AmberButton(title: "Try 14 days free", sub: "then € 46,99 per year", id: "x") {} }.padding(20), name: "kit-amber")
    }

    /// Enabled, disabled and busy rows of both kit buttons; the snapshot helper renders light and dark.
    func testAmberButtonStates() {
        snap(VStack(spacing: 12) {
            AmberButton(title: "Choose a plan", sub: nil, id: "a") {}
            AmberButton(title: "Choose a plan", sub: nil, id: "b") {}.disabled(true)
            AmberButton(title: "Choose a plan", sub: nil, busy: true, id: "c") {}
            AmberButton(title: "Continue", sub: nil, shape: .rounded, id: "d") {}.disabled(true)
        }.padding(20), name: "kit-amber-states")
    }

    func testPrimaryButtonStates() {
        snap(VStack(spacing: 12) {
            AccPrimaryButton(title: "Sign in", id: "a") {}
            AccPrimaryButton(title: "Sign in", id: "b") {}.disabled(true)
            AccPrimaryButton(title: "Unlocking vault...", busy: true, id: "c") {}.disabled(true)
            AccPrimaryButton(title: "Sign in", outlined: true, id: "d") {}.disabled(true)
        }.padding(20), name: "kit-primary-states")
    }
}
