import BeebeebWide
import SwiftUI

/// Signing in, the first setup and the lock in a large window: the parts of the page on an iPhone, straight under each other, laid as one block
/// (`BlockPage`: `blockPart` says what goes to the left half, `blockCentred` what stands in the middle). It brings its own navigation bar.
struct PassBlock<Parts: View>: View {
    typealias Back = (label: String, go: @MainActor () -> Void)

    let ground: Color
    /// Also answers a swipe from the left edge.
    var back: Back?
    /// A cross.
    var close: (@MainActor () -> Void)?
    var closeLabel = "Close"
    @ViewBuilder let parts: () -> Parts

    var body: some View {
        NavigationStack {
            BlockPage(ground: ground, back: back?.go, backLabel: back?.label ?? "Back", close: close, closeLabel: closeLabel, parts: parts)
                .overlay(alignment: .leading) {
                    if let back {
                        Color.clear.frame(width: 18).contentShape(Rectangle())
                            .gesture(DragGesture(minimumDistance: 24).onEnded { if $0.translation.width > 60 { back.go() } })
                    }
                }
        }
    }
}
