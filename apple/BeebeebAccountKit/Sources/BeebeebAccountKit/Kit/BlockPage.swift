import SwiftUI
#if os(iOS)
import BeebeebWide
#endif

// The account pages of the iPhone in a larger window, that of an iPad or an iPhone Duo: the same parts, held together as one block.

private struct IsBlockKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    /// Set by `blockPages` in a large window: the pages below lie as one block (`BlockPage`). False on an ordinary iPhone, and on the Mac.
    var isBlockPage: Bool { get { self[IsBlockKey.self] } set { self[IsBlockKey.self] = newValue } }
}

/// Where a part of a page goes when there are two halves. In one column all of them follow each other as they are written.
enum BlockPart: Sendable {
    /// What the page is: the lockup, the title and the line under it. At the left, and never apart on two sides of a fold.
    case head
    /// At the left too, under the head: the card of "Continue as", or the facts.
    case aside
    /// What you fill in, read or press: at the right.
    case rest
}

private struct BlockPartKey: LayoutValueKey { static let defaultValue = BlockPart.rest }
private struct BlockCentredKey: LayoutValueKey { static let defaultValue = false }

extension View {
    /// For the parts of a page, straight in its content. Only a `BlockPage` reads it.
    func blockPart(_ part: BlockPart) -> some View { layoutValue(key: BlockPartKey.self, value: part) }

    /// A part that is narrower than the block stands in the middle of it, as the buttons do.
    func blockCentred(_ centred: Bool = true) -> some View { layoutValue(key: BlockCentredKey.self, value: centred) }
}

#if os(iOS)
extension View {
    /// Around the pages of the first start, the lock and the plans. The app has `bbWideRoot()` around its root, which measures the window.
    func blockPages() -> some View { modifier(BlockPages()) }
}

private struct BlockPages: ViewModifier {
    @Environment(\.bbWindow) private var window

    func body(content: Content) -> some View { content.environment(\.isBlockPage, BlockWindow.fits(window.size)) }
}

enum BlockWindow {
    /// Not an ordinary iPhone, either way up. The widest iPhone is 440 across its short side and a closed Duo 466, so folding a Duo never
    /// changes the page under what is typed.
    static func fits(_ window: CGSize) -> Bool { min(window.width, window.height) >= 450 }
    /// The top of the page, to scroll back to.
    static let top = "block-page-top"
}

/// How the parts lie: one block, never wider than on an iPhone, the buttons right under what they belong to. It measures its window itself.
/// An iPad: in the middle. A Duo: clear of its fold, in two halves on its side. Back and close are items of the system's bar, so it stands in
/// a `NavigationStack`; the lock has neither.
struct BlockPage<Parts: View>: View {
    typealias Way = @MainActor () -> Void

    let ground: Color
    var back: Way?
    var backLabel = "Back"
    var close: Way?
    var closeLabel = "Close"
    var closeWords = false
    /// Every part under the one before it; `blockPart` says which ones go to the left half.
    @ViewBuilder let parts: () -> Parts

    @Environment(\.bbWindow) private var window

    var body: some View {
        GeometryReader { room in
            ScrollView {
                BlockLayout(room: room.size, edges: room.safeAreaInsets, fold: fold(in: room)) { parts() }
                    .id(BlockWindow.top)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
            // The bar has a ground of its own: what scrolls goes away under it, never behind the clock or a button.
            .overlay(alignment: .top) {
                Color.clear.frame(height: 1).background(ground).allowsHitTesting(false).accessibilityHidden(true)
            }
        }
        .background(ground.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(true)
        .toolbar { bar }
        .accessibilityAction(.escape) { (back ?? close)?() }
    }

    /// The strip of the fold, counted from the top left of the room, when it runs through this page.
    private func fold(in room: GeometryProxy) -> CGRect? {
        guard let fold = window.fold else { return nil }
        let frame = room.frame(in: .global), edges = room.safeAreaInsets
        // With the room under the keyboard: that may not change how the page lies.
        let whole = CGRect(x: frame.minX - edges.leading, y: frame.minY - edges.top,
                           width: frame.width + edges.leading + edges.trailing, height: frame.height + edges.top + edges.bottom)
        return fold.intersects(whole) ? fold.offsetBy(dx: -frame.minX, dy: -frame.minY) : nil
    }

    @ToolbarContentBuilder private var bar: some ToolbarContent {
        if let back {
            ToolbarItem(placement: .topBarLeading) {
                Button { back() } label: { Image(systemName: "chevron.backward") }
                    .accessibilityLabel(backLabel).accessibilityIdentifier("back")
            }
        }
        if let close {
            ToolbarItem(placement: closeWords ? .topBarTrailing : .topBarLeading) {
                Button { close() } label: { if closeWords { Text(closeLabel) } else { Image(systemName: "xmark") } }
                    .accessibilityLabel(closeLabel).accessibilityIdentifier("close")
            }
        }
    }
}

/// The places of the parts. The same views in every form, so that turning and folding keep what is typed. A part without height takes no room.
private struct BlockLayout: Layout {
    private struct Column { let x: CGFloat, width: CGFloat }

    private enum Form {
        /// In the middle of the window, or from the top when it is higher.
        case middle
        /// From the top, as on an iPhone.
        case top
        /// In the middle, over a fold that lies across from the first height to the second.
        case overFold(CGFloat, CGFloat)
        case halves(Column, Column)
    }

    private static let widest: CGFloat = 370, side: CGFloat = 20, gap: CGFloat = 12
    /// Free above the first part, and under the last one.
    private static let above: CGFloat = 8, under: CGFloat = 24
    /// Between a part and the fold.
    private static let clear: CGFloat = 12

    private let room: CGSize
    /// The window or the sheet with its edges, also what is under the keyboard.
    private let whole: CGSize
    private let edges: EdgeInsets
    private let column: Column
    private let form: Form

    init(room: CGSize, edges: EdgeInsets, fold: CGRect?) {
        let whole = CGSize(width: room.width + edges.leading + edges.trailing, height: room.height + edges.top + edges.bottom)
        self.room = room
        self.edges = edges
        self.whole = whole
        column = Self.column(from: 0, to: room.width)
        let onItsSide = whole.width > whole.height
        if onItsSide, let fold, fold.height > fold.width, fold.minX > 300, room.width - fold.maxX > 300 {
            form = .halves(Self.column(from: 0, to: fold.minX), Self.column(from: fold.maxX, to: room.width))
        } else if onItsSide, whole.height < 600, room.width >= 560 {
            // A low window has little width to give away: 16 at the sides, 20 between the halves.
            let width = min(Self.widest, (room.width - 52) / 2), x = (room.width - 2 * width - 20) / 2
            form = .halves(Column(x: x, width: width), Column(x: x + width + 20, width: width))
        } else if let fold, fold.width > fold.height {
            form = .overFold(fold.minY, fold.maxY)
        } else if whole.width < 560, whole.height < 720 {
            form = .top
        } else {
            form = .middle
        }
    }

    /// In the middle between two places from left to right.
    private static func column(from start: CGFloat, to end: CGFloat) -> Column {
        let width = max(0, min(widest, end - start - 2 * side))
        return Column(x: start + (end - start - width) / 2, width: width)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        CGSize(width: room.width, height: lay(subviews).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, spot) in zip(subviews, lay(subviews).spots) {
            let centred = view[BlockCentredKey.self]
            view.place(at: CGPoint(x: bounds.minX + (centred ? spot.midX : spot.minX), y: bounds.minY + spot.minY), anchor: centred ? .top : .topLeading,
                       proposal: ProposedViewSize(width: spot.width, height: nil))
        }
    }

    // MARK: places

    private func lay(_ subviews: Subviews) -> (spots: [CGRect], height: CGFloat) {
        let parts = subviews.map { $0[BlockPartKey.self] }
        var columns = [Column](repeating: column, count: subviews.count)
        var tops: [CGFloat]
        let heights: [CGFloat]

        if case .halves(let left, let right) = form {
            let inHalves = parts.indices.map { parts[$0] == .rest ? right : left }
            let high = Self.heights(subviews, inHalves)
            let first = parts.indices.filter { parts[$0] != .rest }, second = parts.indices.filter { parts[$0] == .rest }
            if Self.length(first.map { high[$0] }) > 0, Self.length(second.map { high[$0] }) > 0 {
                columns = inHalves
                heights = high
                let start = begin(max(Self.length(first.map { high[$0] }), Self.length(second.map { high[$0] })))
                tops = high.map { _ in start }
                for half in [first, second] {
                    for (index, top) in zip(half, Self.stack(half.map { high[$0] }, from: start)) { tops[index] = top }
                }
            } else {
                // Only one half has something: all of it in one column, that lies on no fold.
                let one = whole.height < 600 ? column : right
                columns = columns.map { _ in one }
                heights = Self.heights(subviews, columns)
                tops = Self.stack(heights, from: begin(Self.length(heights)))
            }
        } else {
            heights = Self.heights(subviews, columns)
            switch form {
            case .overFold(let start, let end):
                let fold = (start - Self.clear)...(end + Self.clear)
                tops = clearOfFold(heights, parts, fold)
                if isTyping, hidden(tops, heights) > 0 { tops = aboveKeyboard(heights, fold) }
            case .top: tops = Self.stack(heights, from: max(32 - edges.top, Self.above))
            case .middle, .halves: tops = Self.stack(heights, from: begin(Self.length(heights)))
            }
        }

        let spots = columns.indices.map { CGRect(x: columns[$0].x, y: tops[$0], width: columns[$0].width, height: heights[$0]) }
        let end = spots.filter { $0.height > 0 }.map(\.maxY).max() ?? 0
        return (spots, max(room.height, end + Self.under))
    }

    private static func heights(_ subviews: Subviews, _ columns: [Column]) -> [CGFloat] {
        zip(subviews, columns).map { $0.sizeThatFits(ProposedViewSize(width: $1.width, height: nil)).height }
    }

    /// The parts under each other.
    private static func length(_ heights: [CGFloat]) -> CGFloat {
        let shown = heights.filter { $0 > 0 }
        return shown.reduce(0, +) + gap * CGFloat(max(0, shown.count - 1))
    }

    private static func stack(_ heights: [CGFloat], from start: CGFloat) -> [CGFloat] {
        var y = start
        return heights.map { height in
            defer { if height > 0 { y += height + gap } }
            return y
        }
    }

    /// Where something this high begins to stand in the middle of the window. The keyboard only pushes it up as far as it has to; what is higher
    /// than the room begins at the top.
    private func begin(_ height: CGFloat) -> CGFloat {
        max(Self.above, min(whole.height / 2 - edges.top - height / 2, room.height - height - Self.above))
    }

    /// Some parts end above the fold and the others begin under it, as evenly as they can.
    private func clearOfFold(_ heights: [CGFloat], _ parts: [BlockPart], _ fold: ClosedRange<CGFloat>) -> [CGFloat] {
        // The head never lies on both sides.
        let least = parts.lastIndex(of: .head).map { $0 + 1 } ?? 0
        let ways = (least...heights.count).filter { Self.length(Array(heights[..<$0])) <= fold.lowerBound - Self.above }
        let best = ways.min { apart($0, heights) < apart($1, heights) }
        if let best {
            let first = Array(heights[..<best])
            return Self.stack(first, from: fold.lowerBound - Self.length(first)) + Self.stack(Array(heights[best...]), from: fold.upperBound)
        }
        // Not even the head fits above it, as with very large letters: from the top.
        return stepOver(fold, heights, from: Self.above)
    }

    /// The parts under each other; only one that would lie on the fold gives way, to under it.
    private func stepOver(_ fold: ClosedRange<CGFloat>, _ heights: [CGFloat], from start: CGFloat) -> [CGFloat] {
        var y = start
        return heights.map { height in
            if height > 0, y < fold.upperBound, y + height > fold.lowerBound { y = fold.upperBound }
            defer { if height > 0 { y += height + Self.gap } }
            return y
        }
    }

    /// The keyboard lies right under the fold and would cover what stands there. So while somebody types the block begins at the top, always at the
    /// same height: a line that comes or goes moves nothing above it. A part on the fold gives way when everything still ends above the keyboard.
    private func aboveKeyboard(_ heights: [CGFloat], _ fold: ClosedRange<CGFloat>) -> [CGFloat] {
        let overFold = stepOver(fold, heights, from: Self.above)
        return hidden(overFold, heights) == 0 ? overFold : Self.stack(heights, from: Self.above)
    }

    /// The keyboard is there: it counts as an edge of the room, and a bar at the bottom is never this high.
    private var isTyping: Bool { edges.bottom > 120 }

    /// How many parts are not wholly above the keyboard when nothing is scrolled.
    private func hidden(_ tops: [CGFloat], _ heights: [CGFloat]) -> Int {
        zip(tops, heights).filter { $1 > 0 && $0 + $1 > room.height }.count
    }

    private func apart(_ count: Int, _ heights: [CGFloat]) -> CGFloat {
        abs(Self.length(Array(heights[..<count])) - Self.length(Array(heights[count...])))
    }
}
#endif
