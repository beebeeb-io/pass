import SwiftUI

/// The strip of the fold, in points of the window.
enum Fold {
    /// What we measured, for as long as the system does not answer: the unfolded Duo has its fold in the middle, 24 wide.
    static func measured(in size: CGSize) -> CGRect? {
        switch (size.width, size.height) {
        case (951, 669): CGRect(x: 463.5, y: 0, width: 24, height: 669)
        case (669, 951): CGRect(x: 0, y: 463.5, width: 669, height: 24)
        default: nil
        }
    }

    #if os(iOS)
    /// The strip in the window of a view that is as large as the window, or nil when there is no fold.
    @MainActor static func strip(in view: UIView) -> CGRect? {
        // TO CHECK ON THE MAC: written from Apple's documentation, not compiled here. The type is there since iOS 27.1, not 27.0.
        // A Duo that lies flat names its fold as not active; a page may not jump when it is bent, so that one counts too.
        if #available(iOS 27.1, *),
           let region = view.reservedRegions(kind: .division, options: .includeInactive).first, !region.frame.isEmpty {
            return view.convert(region.frame, to: nil)
        }
        return measured(in: view.bounds.size.whole)
    }
    #endif
}

extension CGSize {
    /// Rounded to whole points.
    var whole: CGSize { CGSize(width: width.rounded(), height: height.rounded()) }
}

/// Where a view stands from left to right in the window. Not its height: that changes with every scroll.
struct Span: Equatable {
    var minX: CGFloat = 0
    var width: CGFloat = 0
    var maxX: CGFloat { minX + width }

    init() {}
    /// In whole points, as the size of the window.
    init(_ frame: CGRect) { minX = frame.minX.rounded(); width = frame.width.rounded() }

    /// The fold, when it runs from top to bottom through this view with room at both sides of it.
    func crossed(by fold: CGRect?) -> CGRect? {
        guard let fold, fold.height > fold.width, fold.minX > minX + 1, fold.maxX < maxX - 1 else { return nil }
        return fold
    }
}

#if os(iOS)
/// The strip, and the size of the window in which it was read.
struct FoldReading: Equatable {
    let size: CGSize
    let strip: CGRect?
}

/// An empty view as large as the window that tells where the fold is, and tells it again when that changes.
struct FoldProbe: UIViewRepresentable {
    let onRead: (FoldReading) -> Void

    func makeUIView(context: Context) -> ProbeView {
        let view = ProbeView()
        view.isUserInteractionEnabled = false
        view.onRead = onRead
        return view
    }

    func updateUIView(_ view: ProbeView, context: Context) { view.onRead = onRead }

    final class ProbeView: UIView {
        var onRead: ((FoldReading) -> Void)?
        private var last: FoldReading?

        override class var requiresConstraintBasedLayout: Bool { true }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            setNeedsUpdateConstraints()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            if last?.size != bounds.size.whole { setNeedsUpdateConstraints() }
        }

        /// UIKit runs this again by itself when a region that was read here changes.
        override func updateConstraints() {
            super.updateConstraints()
            guard window != nil, !bounds.isEmpty else { return }
            let reading = FoldReading(size: bounds.size.whole, strip: Fold.strip(in: self))
            guard reading != last else { return }
            last = reading
            // Not now: this is in the middle of a layout, and the answer changes that layout.
            DispatchQueue.main.async { [weak self] in self?.onRead?(reading) }
        }
    }
}
#endif
