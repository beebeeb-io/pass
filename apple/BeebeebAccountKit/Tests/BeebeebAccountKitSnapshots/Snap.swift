import SwiftUI
import XCTest
@testable import BeebeebAccountKit

/// Renders `view` light and dark at iPhone 16 Pro size into $BB_SNAP_DIR as shot-<name>.png / shot-<name>-dark.png.
/// No-op when BB_SNAP_DIR is unset.
@MainActor
func snap<V: View>(_ view: V, name: String) {
    guard let dir = ProcessInfo.processInfo.environment["BB_SNAP_DIR"], !dir.isEmpty else { return }
    try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    for dark in [false, true] {
        let scheme: ColorScheme = dark ? .dark : .light
        let content = AccountKitThemed { view.frame(width: 402, height: 874).background(Color(.systemGroupedBackground)) }
            .environment(\.colorScheme, scheme)
        let r = ImageRenderer(content: content)
        r.scale = 3
        r.proposedSize = ProposedViewSize(width: 402, height: 874)
        guard let png = r.uiImage?.pngData() else { continue }
        try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("shot-\(name)\(dark ? "-dark" : "").png"))
    }
}
