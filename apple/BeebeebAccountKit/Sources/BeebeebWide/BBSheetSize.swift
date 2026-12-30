import SwiftUI

public extension View {
    /// On the content of a sheet: at most 560 wide, in the middle. Narrow: the sheet of the phone, untouched.
    func bbSheetSize() -> some View {
        #if os(iOS)
        modifier(SheetSize())
        #else
        self
        #endif
    }
}

#if os(iOS)
private struct SheetSize: ViewModifier {
    @Environment(\.bbWidth) private var width

    func body(content: Content) -> some View {
        content.presentationSizing(SheetSizing(isNarrow: width == .narrow)).environment(\.bbKnowsPushes, false).environment(\.bbSheetHost, nil)
    }
}

/// One type for both, so that a sheet that is open stays the same one when the width changes.
private struct SheetSizing: PresentationSizing {
    let isNarrow: Bool

    func proposedSize(for root: PresentationSizingRoot, context: PresentationSizingContext) -> ProposedViewSize {
        if isNarrow { return size(.automatic, root, context) }
        let form = size(.form, root, context)
        return ProposedViewSize(width: min(form.width ?? 560, 560), height: form.height)
    }

    private func size(_ sizing: some PresentationSizing, _ root: PresentationSizingRoot, _ context: PresentationSizingContext) -> ProposedViewSize {
        sizing.proposedSize(for: root, context: context)
    }
}
#endif
