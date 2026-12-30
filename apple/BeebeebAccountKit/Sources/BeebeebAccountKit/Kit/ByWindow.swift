#if os(iOS)
import BeebeebWide
import SwiftUI

/// One page in its two forms, made of the same parts: one block on an iPad and an iPhone Duo (`BlockPage`), the page as it is on an ordinary
/// iPhone. What is typed and chosen stands in the view around it, so a window that is made smaller loses nothing.
struct ByWindow<Block: View, Phone: View>: View {
    @Environment(\.bbWindow) private var window
    @ViewBuilder let block: () -> Block
    @ViewBuilder let phone: () -> Phone
    /// The ZStack makes it one view: a task, a cover or an onAppear around it stays when the form changes.
    var body: some View { ZStack { if BlockWindow.fits(window.size) { block() } else { phone() } } }
}
#endif
