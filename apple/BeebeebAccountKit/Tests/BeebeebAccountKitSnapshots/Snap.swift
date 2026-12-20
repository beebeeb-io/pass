import SwiftUI
import UIKit
import XCTest
@testable import BeebeebAccountKit

/// Renders `view` light and dark at iPhone 16 Pro size into $BB_SNAP_DIR as shot-<name>.png / shot-<name>-dark.png.
/// The view is hosted in a real window and drawn with drawHierarchy: ImageRenderer draws a no-entry glyph for buttons, text
/// fields and scroll views. No-op when BB_SNAP_DIR is unset.
@MainActor
func snap<V: View>(_ view: V, name: String) {
    guard let dir = ProcessInfo.processInfo.environment["BB_SNAP_DIR"], !dir.isEmpty else { return }
    try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let size = CGSize(width: 402, height: 874)
    for dark in [false, true] {
        let content = AccountKitThemed { view.frame(width: size.width, height: size.height).background(Color(.systemGroupedBackground)) }
        let host = UIHostingController(rootView: content)
        host.view.frame = CGRect(origin: .zero, size: size)
        let window = UIWindow(frame: host.view.frame)
        window.overrideUserInterfaceStyle = dark ? .dark : .light
        window.rootViewController = host
        window.isHidden = false
        window.layoutIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        let format = UIGraphicsImageRendererFormat(); format.scale = 3
        let image = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
            host.view.layer.render(in: ctx.cgContext)
        }
        if let png = image.pngData() {
            try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("shot-\(name)\(dark ? "-dark" : "").png"))
        }
        window.isHidden = true
    }
}
