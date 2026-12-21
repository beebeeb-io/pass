import SwiftUI
import UIKit
import XCTest
@testable import BeebeebAccountKit

/// A dark disabled amber button must show #7c5b00, not the plain style's dimmed #3e2e00 (task 43).
@MainActor
final class DisabledAmberTests: XCTestCase {
    private func pixel(_ view: some View, x: Int, yFraction: Double) -> (Int, Int, Int) {
        let size = CGSize(width: 402, height: 874)
        let host = UIHostingController(rootView: AccountKitThemed { view.frame(width: size.width, height: size.height).background(Color(.systemGroupedBackground)) })
        host.view.frame = CGRect(origin: .zero, size: size)
        let window = UIWindow(frame: host.view.frame)
        window.overrideUserInterfaceStyle = .dark
        window.rootViewController = host
        window.isHidden = false
        window.layoutIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        let format = UIGraphicsImageRendererFormat(); format.scale = 1
        let img = UIGraphicsImageRenderer(size: size, format: format).image { host.view.layer.render(in: $0.cgContext) }
        window.isHidden = true
        let cg = img.cgImage!
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(cg, in: CGRect(x: -x, y: -(cg.height - 1 - Int(Double(cg.height) * yFraction)), width: cg.width, height: cg.height))
        return (Int(px[0]), Int(px[1]), Int(px[2]))
    }

    func testDarkDisabledVerifyFill() {
        let backend = FakeAuth()
        let v = SecondFactorView(backend: backend, onDone: {}, onBack: {}, code: "", backup: false, issue: nil, autoFocus: false)
        let p = pixel(v.safeAreaPadding(.top, 59).safeAreaPadding(.bottom, 34), x: 60, yFraction: 0.935)
        XCTAssertLessThanOrEqual(abs(p.0 - 0x7c), 0x10, "r \(p)")
        XCTAssertLessThanOrEqual(abs(p.1 - 0x5b), 0x10, "g \(p)")
        XCTAssertLessThanOrEqual(abs(p.2 - 0x00), 0x10, "b \(p)")
    }
}
